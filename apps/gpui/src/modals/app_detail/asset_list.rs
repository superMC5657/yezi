//! `AppDetailModal` 可折叠构建资产抽屉：默认收起，经操作栏「资产 N」展开；
//! 按宿主 OS/Arch 相关度排序，独立滚动并支持切换选用、单资产直下与外链直达。

use crate::components::{selectable_text, selectable_text_line};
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
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Sizable as _};
use yezi_core::models::{ActionAvailability, ReleaseAsset};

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
        return all_sorted.iter().find(|a| a.name == sel).cloned();
    }
    // 0. 后端选出的宿主推荐资产
    if let Some(found) = all_sorted
        .iter()
        .find(|a| a.recommended && asset_matches_host_os(a, os))
    {
        return Some(found.clone());
    }
    // Without a unique recommendation, prefer the first asset in Core's host
    // order that this machine can directly install/update, then one that can be
    // attempted after inspection (excluding explicit-only observed MSIX choices),
    // and finally a downloadable host asset or sole downloadable file.
    if all_sorted.iter().any(|a| a.actions.is_some()) {
        let auto_eligible = |a: &ReleaseAsset| {
            a.actions
                .is_some_and(|actions| actions.observed_package_choice.is_none())
        };
        if let Some(direct) = all_sorted.iter().find(|a| {
            auto_eligible(a)
                && a.actions.is_some_and(|actions| {
                    matches!(actions.install, ActionAvailability::Available)
                        || matches!(actions.update, ActionAvailability::Available)
                })
        }) {
            return Some(direct.clone());
        }
        if let Some(inspectable) = all_sorted.iter().find(|a| {
            auto_eligible(a)
                && asset_matches_host_os(a, os)
                && a.actions.is_some_and(|actions| {
                    actions.install.can_attempt() || actions.update.can_attempt()
                })
        }) {
            return Some(inspectable.clone());
        }
        if let Some(host_download) = all_sorted.iter().find(|a| {
            auto_eligible(a)
                && asset_matches_host_os(a, os)
                && a.actions
                    .is_some_and(|actions| actions.download.can_attempt())
        }) {
            return Some(host_download.clone());
        }
        return match all_sorted {
            [single]
                if auto_eligible(single)
                    && single
                        .actions
                        .is_some_and(|actions| actions.download.can_attempt()) =>
            {
                Some(single.clone())
            }
            _ => None,
        };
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
    let projected = releases.iter().all(|a| a.actions.is_some());
    let all_sorted = if projected {
        // Native get_app_details publishes host order together with capability data.
        products
    } else if products.is_empty() {
        sort_assets_by_relevance(releases, os, arch, repo_name)
    } else {
        sort_assets_by_relevance(&products, os, arch, repo_name)
    };
    let primary = select_primary_asset(&all_sorted, selected_asset_name, os, arch);

    SortedAssetsResult {
        all_sorted,
        primary,
    }
}

fn capability_reasons(a: &ReleaseAsset, locale: Locale) -> Vec<&'static str> {
    use yezi_core::models::ActionAvailability as A;
    let Some(actions) = a.actions else {
        return Vec::new();
    };
    let install = match actions.install {
        A::Available => None,
        A::RequiresInspection => Some("detail.asset_reason.requires_inspection"),
        A::WrongPlatform => Some("detail.asset_reason.wrong_platform"),
        A::WrongArchitecture => Some("detail.asset_reason.wrong_architecture"),
        A::UnsupportedFormat => Some("detail.asset_reason.unsupported_format"),
        A::RequiresWindowsAppInstaller => {
            Some("detail.asset_reason.requires_windows_app_installer")
        }
        A::RequiresSystemRpmUpdate => Some("detail.asset_reason.requires_system_rpm_update"),
        A::MissingPackageTool => Some("detail.asset_reason.missing_package_tool"),
        A::MissingAuthorizationTool => Some("detail.asset_reason.missing_authorization_tool"),
        A::MissingRemovalHelper => Some("detail.asset_reason.missing_removal_helper"),
    };
    install
        .into_iter()
        .chain(
            (actions.uninstall == A::MissingRemovalHelper && actions.install != actions.uninstall)
                .then_some("detail.asset_reason.missing_removal_helper"),
        )
        .map(|key| t(locale, key))
        .collect()
}

pub fn render_asset_list(
    sorted: &SortedAssetsResult,
    show_all_assets: bool,
    is_busy: bool,
    observed_selection: Option<&str>,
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
    let success_colors = NoticeTone::Success.colors(palette);

    let total = sorted.all_sorted.len();
    let rows: Vec<AnyElement> = sorted
        .all_sorted
        .iter()
        .enumerate()
        .map(|(ix, asset)| {
            let is_selected = if asset
                .actions
                .is_some_and(|a| a.observed_package_choice.is_some())
            {
                observed_selection == Some(asset.name.as_str())
            } else {
                asset.name == primary_name
            };
            let name_for_select = asset.name.clone();
            let direct_url = asset.download_url.clone();
            let sha_entry: Option<(String, String)> = asset
                .sha256
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| (format!("SHA-256: {s}"), s.to_string()));

            let mut meta_line = t_args(
                locale,
                "detail.asset_meta",
                &[
                    ("os", &asset.os),
                    ("arch", &asset.arch),
                    ("kind", &asset.kind),
                    ("size", &format_bytes(asset.size_bytes)),
                ],
            );

            let reasons = capability_reasons(asset, locale);
            let has_reason = !reasons.is_empty();
            for reason in reasons {
                meta_line.push_str(" · ");
                meta_line.push_str(reason);
            }

            h_flex()
                .id(("detail-asset-row", ix))
                .w_full()
                .px(px(20.0))
                .py(px(12.0))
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
                                .gap(px(8.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .debug_selector(move || format!("detail-asset-name-{ix}"))
                                        .text_color(palette.text_primary)
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .child(selectable_text_line(
                                            ("detail-asset-name", ix),
                                            &asset.name,
                                        )),
                                )
                                .when(is_selected, |row| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(theme.radii.xs)
                                            .bg(success_colors.background)
                                            .text_color(success_colors.text)
                                            .text_size(theme.typography.xs)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .child(t(locale, "detail.asset_current")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_color(palette.text_tertiary)
                                .text_size(theme.typography.xs)
                                .when(has_reason, |label| {
                                    label.debug_selector(|| "detail-asset-host-reason".into())
                                })
                                .child(selectable_text_line(
                                    ("detail-asset-meta", ix),
                                    &meta_line,
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(6.0))
                        .when_some(sha_entry, |row, (sha_txt, full_sha)| {
                            let tip: SharedString = t_args(
                                locale,
                                "detail.asset_sha_title",
                                &[("sha", full_sha.as_str())],
                            )
                            .into();
                            row.child(
                                div()
                                    .id(("detail-asset-sha", ix))
                                    .debug_selector(move || format!("detail-asset-sha-{ix}"))
                                    .max_w(px(120.0))
                                    .overflow_hidden()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(theme.radii.xs)
                                    .bg(palette.bg_fill_control)
                                    .text_color(palette.text_primary)
                                    .text_size(theme.typography.xs)
                                    .font_family(theme.mono_font_family.clone())
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(tip.clone()).build(window, cx)
                                    })
                                    .child(selectable_text_line(
                                        ("detail-asset-sha-text", ix),
                                        &sha_txt,
                                    )),
                            )
                        })
                        .child(if is_selected {
                            let tip: SharedString = t(locale, "detail.asset_selected_title").into();
                            h_flex()
                                .id(("detail-asset-select", ix))
                                .debug_selector(move || format!("detail-asset-action-{ix}"))
                                .h(px(28.0))
                                .min_w(px(56.0))
                                .px(px(10.0))
                                .items_center()
                                .justify_center()
                                .rounded(theme.radii.sm)
                                .bg(palette.bg_fill_control)
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .when(is_busy, |d| d.opacity(0.5).cursor_default())
                                .when(!is_busy, |d| {
                                    d.cursor_pointer()
                                        .hover(|s| s.bg(palette.bg_fill_control_hover))
                                })
                                .tooltip(move |window, cx| {
                                    Tooltip::new(tip.clone()).build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !is_busy {
                                        this.select_asset(name_for_select.clone(), cx);
                                    }
                                }))
                                .child(t(locale, "detail.asset_selected"))
                                .into_any_element()
                        } else {
                            Button::new(("detail-asset-select", ix))
                                .debug_selector(move || format!("detail-asset-action-{ix}"))
                                .secondary()
                                .small()
                                .h(px(28.0))
                                .min_w(px(56.0))
                                .disabled(is_busy)
                                .label(SharedString::from(t(locale, "detail.asset_select")))
                                .tooltip(SharedString::from(t(locale, "detail.asset_select_title")))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.select_asset(name_for_select.clone(), cx);
                                }))
                                .into_any_element()
                        })
                        .when(!direct_url.trim().is_empty(), |row| {
                            row.child(
                                Button::new(("detail-asset-direct", ix))
                                    .secondary()
                                    .small()
                                    .h(px(28.0))
                                    .min_w(px(56.0))
                                    .label(SharedString::from(t(
                                        locale,
                                        "detail.asset_direct_link",
                                    )))
                                    .tooltip(SharedString::from(t(
                                        locale,
                                        "detail.asset_download_title",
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
        .bg(palette.bg_card)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .px(px(16.0))
                .py(px(12.0))
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .border_b_1()
                .border_color(palette.border_subtle)
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(
                            selectable_text("detail-assets-title", t(locale, "detail.assets_title"))
                                .whitespace_nowrap(),
                        ),
                )
                .child({
                    let host_match = t_args(
                        locale,
                        "detail.asset_host_match",
                        &[("os", os), ("arch", arch)],
                    );
                    div()
                        .debug_selector(|| "detail-assets-host-match".into())
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.sm)
                        .child(
                            selectable_text("detail-assets-host-match", &host_match)
                                .whitespace_nowrap(),
                        )
                }),
        )
        .child(
            v_flex()
                .relative()
                .w_full()
                .max_h(px(200.0))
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

    #[test]
    fn local_asset_reason_copy_separates_installation_from_removal_in_both_locales() {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let mut item = asset("tool.deb", "linux", "x86_64", false);
        assert!(capability_reasons(&item, Locale::EnUs).is_empty());
        item.actions = Some(ReleaseActions {
            observed_package_choice: None,
            install: A::MissingPackageTool,
            update: A::MissingPackageTool,
            download: A::Available,
            uninstall: A::MissingRemovalHelper,
        });
        assert_eq!(
            capability_reasons(&item, Locale::EnUs),
            [
                "Required system package tool not found",
                "Removal requires the system package manager"
            ]
        );
        item.actions.as_mut().unwrap().install = A::Available;
        assert_eq!(
            capability_reasons(&item, Locale::ZhCn),
            ["卸载需使用系统包管理器"]
        );
    }

    #[test]
    fn authoritative_default_first_runnable_removal_and_fresh_explicit_choice() {
        use yezi_core::models::{ActionAvailability as A, ReleaseActions};
        let mut alpha = asset("demo-alpha-setup.exe", "windows", "x86_64", false);
        alpha.actions = Some(ReleaseActions {
            observed_package_choice: None,
            install: A::Available,
            update: A::Available,
            download: A::Available,
            uninstall: A::RequiresInspection,
        });
        let mut beta = alpha.clone();
        beta.name = "demo-beta-setup.exe".into();
        let files = [beta.clone(), alpha.clone()];
        let default =
            prepare_sorted_assets_for_host(&files, Some("demo"), None, "windows", "x86_64")
                .primary
                .map(|asset| asset.name);
        assert!(default.is_some_and(|name| files.iter().any(|f| f.name == name)));
        let choose = |items: &[ReleaseAsset], file: &str| {
            prepare_sorted_assets_for_host(items, Some("demo"), Some(file), "windows", "x86_64")
                .primary
                .map(|asset| asset.name)
        };
        assert_eq!(
            choose(&files, &alpha.name).as_deref(),
            Some(alpha.name.as_str())
        );
        beta.recommended = true;
        let remaining = std::slice::from_ref(&beta);
        assert_eq!(choose(remaining, &alpha.name), None);
        assert_eq!(
            choose(remaining, &beta.name).as_deref(),
            Some(beta.name.as_str())
        );
    }

    fn asset(name: &str, os: &str, arch: &str, recommended: bool) -> ReleaseAsset {
        ReleaseAsset {
            upstream_id: None,
            name: name.to_string(),
            download_url: format!("https://example.com/{name}"),
            size_bytes: 1024,
            sha256: None,
            os: os.to_string(),
            arch: arch.to_string(),
            kind: "portable_zip".to_string(),
            recommended,
            actions: None,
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
