//! `AppDetailModal` 可折叠构建资产抽屉：默认收起，经操作栏「资产 N」展开；
//! 按宿主 OS/Arch 相关度排序，独立滚动并支持切换选用、单资产直下与外链直达。

use crate::assets::YeziIcon;
use crate::components::{CountBadge, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{render_vertical_scrollbar, AppDetailModal};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    format_bytes, host_arch, host_os, is_product_asset_name, sort_assets_by_relevance,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Context, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use yezi_core::models::ReleaseAsset;

/// 按宿主环境排序后的构建资产快照。
pub struct SortedAssetsResult {
    pub all_sorted: Vec<ReleaseAsset>,
    pub primary: Option<ReleaseAsset>,
}

fn asset_matches_host_os(asset: &ReleaseAsset, os: &str) -> bool {
    let a_os = asset.os.trim().to_ascii_lowercase();
    a_os == os || a_os == "all"
}

fn select_primary_asset(
    all_sorted: &[ReleaseAsset],
    selected_asset_name: Option<&str>,
    os: &str,
    arch: &str,
) -> Option<ReleaseAsset> {
    if let Some(sel) = selected_asset_name {
        if let Some(found) = all_sorted.iter().find(|a| a.name == sel) {
            return Some(found.clone());
        }
    }
    // 0. 后端选出的宿主推荐资产
    if let Some(found) = all_sorted
        .iter()
        .find(|a| a.recommended && asset_matches_host_os(a, os))
    {
        return Some(found.clone());
    }
    // 1. 宿主系统 + 精准架构
    if let Some(found) = all_sorted
        .iter()
        .find(|a| asset_matches_host_os(a, os) && a.arch.eq_ignore_ascii_case(arch))
    {
        return Some(found.clone());
    }
    // 2. 通用架构 universal
    if let Some(found) = all_sorted
        .iter()
        .find(|a| asset_matches_host_os(a, os) && a.arch.eq_ignore_ascii_case("universal"))
    {
        return Some(found.clone());
    }
    // 3. x86_64 宿主兜底 x86
    if arch == "x86_64" {
        if let Some(found) = all_sorted
            .iter()
            .find(|a| asset_matches_host_os(a, os) && a.arch.eq_ignore_ascii_case("x86"))
        {
            return Some(found.clone());
        }
    }
    // 4. 同系统任意架构
    if let Some(found) = all_sorted.iter().find(|a| asset_matches_host_os(a, os)) {
        return Some(found.clone());
    }
    all_sorted.first().cloned()
}

pub fn prepare_sorted_assets(
    releases: &[ReleaseAsset],
    repo_name: Option<&str>,
    selected_asset_name: Option<&str>,
) -> SortedAssetsResult {
    prepare_sorted_assets_for_host(
        releases,
        repo_name,
        selected_asset_name,
        host_os(),
        host_arch(),
    )
}

pub(crate) fn prepare_sorted_assets_for_host(
    releases: &[ReleaseAsset],
    repo_name: Option<&str>,
    selected_asset_name: Option<&str>,
    os: &str,
    arch: &str,
) -> SortedAssetsResult {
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
    let primary = select_primary_asset(&all_sorted, selected_asset_name, os, arch);

    SortedAssetsResult {
        all_sorted,
        primary,
    }
}

pub fn render_asset_list(
    app_id: &str,
    sorted: &SortedAssetsResult,
    show_all_assets: bool,
    scroll_handle: &ScrollHandle,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    if !show_all_assets || sorted.all_sorted.is_empty() {
        return div().into_any_element();
    }

    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let os = host_os();
    let arch = host_arch();
    let primary_name = sorted
        .primary
        .as_ref()
        .map(|a| a.name.as_str())
        .unwrap_or("");

    let total = sorted.all_sorted.len();
    let rows: Vec<AnyElement> = sorted
        .all_sorted
        .iter()
        .enumerate()
        .map(|(ix, asset)| {
            let is_selected = asset.name == primary_name;
            let name_for_select = asset.name.clone();
            let name_for_dl = asset.name.clone();
            let direct_url = asset.download_url.clone();
            let app_id_owned = app_id.to_string();
            let sha_prefix: Option<String> = asset
                .sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let short: String = s.chars().take(10).collect();
                    format!("SHA-256: {short}...")
                });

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
                .pl(px(16.0))
                .pr(px(22.0))
                .py(px(10.0))
                .gap(px(12.0))
                .items_center()
                .justify_between()
                .when(ix + 1 < total, |row| {
                    row.border_b_1().border_color(palette.border_subtle)
                })
                .hover(|s| s.bg(palette.bg_hover))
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
                                        .child(asset.name.clone()),
                                )
                                .when(is_selected, |row| {
                                    row.child(
                                        StatusTag::new(t(locale, "detail.asset_current"))
                                            .tone(NoticeTone::Success),
                                    )
                                }),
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
                        .when_some(sha_prefix, |row, sha_txt| {
                            row.child(
                                div()
                                    .max_w(px(130.0))
                                    .truncate()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(theme.radii.xs)
                                    .bg(palette.bg_fill_control)
                                    .text_color(palette.text_tertiary)
                                    .text_size(theme.typography.xs)
                                    .font_family(theme.mono_font_family.clone())
                                    .child(sha_txt),
                            )
                        })
                        .child({
                            let mut select_btn = Button::new(("detail-asset-select", ix))
                                .xsmall()
                                .min_w(px(52.0))
                                .label(SharedString::from(if is_selected {
                                    t(locale, "detail.asset_selected")
                                } else {
                                    t(locale, "detail.asset_select")
                                }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_asset(name_for_select.clone(), cx);
                                }));
                            select_btn = if is_selected {
                                select_btn.primary()
                            } else {
                                select_btn.secondary()
                            };
                            select_btn
                        })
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
                        .when(!direct_url.trim().is_empty(), |row| {
                            row.child(
                                Button::new(("detail-asset-direct", ix))
                                    .secondary()
                                    .xsmall()
                                    .label(SharedString::from(t(
                                        locale,
                                        "detail.asset_direct_link",
                                    )))
                                    .on_click(move |_, _, cx| {
                                        crate::utils::external::open_external_url_in_background(
                                            &direct_url,
                                            cx,
                                        );
                                    }),
                            )
                        }),
                )
                .into_any_element()
        })
        .collect();

    v_flex()
        .w_full()
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.card_bg_subtle)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .pl(px(16.0))
                .pr(px(22.0))
                .py(px(10.0))
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(t(locale, "detail.assets_title")),
                        )
                        .child(CountBadge::new(sorted.all_sorted.len())),
                )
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
        .child(
            v_flex()
                .relative()
                .w_full()
                .max_h(px(210.0))
                .overflow_hidden()
                .child(
                    div()
                        .id("detail-asset-list-scroll")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll_handle)
                        .child(v_flex().w_full().children(rows)),
                )
                .child(render_vertical_scrollbar(
                    "detail-asset-list-scrollbar",
                    scroll_handle,
                )),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, os: &str, arch: &str, recommended: bool) -> ReleaseAsset {
        ReleaseAsset {
            name: name.to_string(),
            download_url: format!("https://example.com/{name}"),
            size_bytes: 1024,
            sha256: None,
            os: os.to_string(),
            arch: arch.to_string(),
            kind: "portable_zip".to_string(),
            recommended,
        }
    }

    #[test]
    fn prepare_sorted_assets_retains_all_products_and_follows_five_tier_priority() {
        let releases = vec![
            asset("pi-darwin-arm64.tar.gz", "macos", "aarch64", false),
            asset("pi-linux-x64.tar.gz", "linux", "x86_64", false),
            asset("pi-windows-arm64.zip", "windows", "aarch64", false),
            asset("pi-windows-x64.zip", "windows", "x86_64", false),
            asset("pi-windows-x64.zip.sha256", "windows", "x86_64", false),
        ];

        // 过滤 .sha256，保留全部 4 个产物资产，并精准命中 windows/x86_64
        let res = prepare_sorted_assets_for_host(&releases, Some("pi"), None, "windows", "x86_64");
        assert_eq!(res.all_sorted.len(), 4);
        assert_eq!(
            res.primary.as_ref().map(|a| a.name.as_str()),
            Some("pi-windows-x64.zip")
        );

        // 用户手动选中其他资产时优先命中手动选择
        let manual = prepare_sorted_assets_for_host(
            &releases,
            Some("pi"),
            Some("pi-linux-x64.tar.gz"),
            "windows",
            "x86_64",
        );
        assert_eq!(
            manual.primary.as_ref().map(|a| a.name.as_str()),
            Some("pi-linux-x64.tar.gz")
        );
    }
}
