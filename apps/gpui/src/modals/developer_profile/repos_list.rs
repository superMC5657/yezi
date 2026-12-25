//! `DeveloperProfileModal` 双仓库分区：已收录应用网格（`CatalogedAppsGrid`）与公开仓库筛选列表（`PublicReposList`）
//! （1:1 对齐 Tauri `CatalogedAppsGrid.tsx` 与 `PublicReposList.tsx`）。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    format_stars, resolve_verified_badge_variant, AppIconFrame, AppIconFrameSize, CountBadge,
    InstallActionButton, InstallStatus, RevealOnFocus as _, SegmentedControl, SegmentedOption,
    SegmentedSize, SegmentedVariant, StatusTag, VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::developer_profile::model::{
    format_relative_push_time, is_repos_list_truncated, language_color, DeveloperRepoSort,
    OtherReposFilterOptions,
};
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::stores::{AppStore, PlatformId};
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::platform_icon;
use crate::views::viewport::Viewport;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::rc::Rc;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::DeveloperRepoItem;

pub fn render_cataloged_apps_grid(
    cataloged: &[DeveloperRepoItem],
    app_store: &Entity<AppStore>,
    cx: &mut Context<DeveloperProfileModal>,
) -> AnyElement {
    if cataloged.is_empty() {
        return div().into_any_element();
    }
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let store_ref = app_store.read(cx);
    let icon_store = store_ref.icon_store();

    let cards: Vec<AnyElement> = cataloged
        .iter()
        .enumerate()
        .map(|(ix, repo)| {
            let app_id = repo.id.clone();
            let mut frame = AppIconFrame::new(repo.name.clone())
                .id(("dev-cat-icon", ix))
                .app_id(repo.id.clone())
                .size(AppIconFrameSize::Md);
            if let Some(store) = &icon_store {
                frame = frame.icon_store(store.clone());
            }
            if let Some(icon) = repo
                .icon
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                frame = frame.icon_source(icon);
            }

            let key = canonical_lookup_id(&repo.id);
            let st = app_store.read(cx);
            let is_installed = st.library.is_installed(&repo.id);
            let is_installing = st.library.installing_app_ids.contains(&key)
                || st
                    .downloads
                    .get(&repo.id)
                    .is_some_and(|t| t.status.is_active());
            let install_status =
                InstallStatus::new(is_installed, Some(is_installed), is_installing);

            let badge_variant =
                resolve_verified_badge_variant(repo.is_verified, repo.source.as_deref(), None);

            let desc_text = if locale == Locale::EnUs {
                repo.description_en
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| repo.description.as_deref().filter(|s| !s.trim().is_empty()))
                    .unwrap_or_else(|| t(locale, "trends.no_desc"))
                    .to_string()
            } else {
                repo.description
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| t(locale, "trends.no_desc"))
                    .to_string()
            };

            let plat_icons: Vec<AnyElement> = repo
                .platforms
                .iter()
                .take(4)
                .filter_map(|p| PlatformId::parse(p))
                .map(|pid| {
                    Icon::new(platform_icon(pid))
                        .size(px(11.0))
                        .text_color(palette.text_tertiary)
                        .into_any_element()
                })
                .collect();

            let lang_dot = language_color(repo.language.as_deref());
            let st_install = app_store.clone();
            let st_launch = app_store.clone();
            let weak_open = cx.weak_entity();

            v_flex()
                .id(("dev-cataloged-card", ix))
                .card_focus(palette.focus_ring, repo.name.clone())
                .flex_1()
                .min_w_0()
                .p(px(16.0))
                .gap(px(8.0))
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .cursor_pointer()
                .hover(|s| {
                    s.bg(palette.bg_hover)
                        .border_color(palette.border_highlight)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_repo_detail(app_id.clone(), cx);
                }))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(8.0))
                        .child(frame)
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(palette.text_primary)
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .child(repo.name.clone()),
                                )
                                .when_some(badge_variant, |r, variant| {
                                    r.child(VerifiedBadge::new(variant).size(VerifiedBadgeSize::Sm))
                                })
                                .when_some(
                                    repo.latest_release_tag
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty()),
                                    |r, tag| {
                                        r.child(
                                            div()
                                                .flex_shrink_0()
                                                .h(px(18.0))
                                                .px(px(4.0))
                                                .flex()
                                                .items_center()
                                                .rounded(theme.radii.xs)
                                                .bg(palette.bg_fill_control)
                                                .text_color(palette.text_tertiary)
                                                .text_size(theme.typography.xs)
                                                .font_family(theme.mono_font_family.clone())
                                                .child(tag.to_string()),
                                        )
                                    },
                                ),
                        ),
                )
                .child(
                    div()
                        .text_color(palette.text_secondary)
                        .text_size(theme.typography.sm)
                        .line_height(relative(1.45))
                        .line_clamp(2)
                        .text_ellipsis()
                        .overflow_hidden()
                        .child(desc_text),
                )
                .child(
                    h_flex()
                        .w_full()
                        .mt_auto()
                        .pt(px(2.0))
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_tertiary)
                                .when(!plat_icons.is_empty(), |r| {
                                    r.child(
                                        h_flex().items_center().gap(px(4.0)).children(plat_icons),
                                    )
                                })
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .font_features(
                                            crate::components::count_badge::tabular_nums(),
                                        )
                                        .child(
                                            Icon::new(YeziIcon::Star)
                                                .size(px(11.0))
                                                .text_color(palette.text_tertiary),
                                        )
                                        .child(format_stars(repo.stars)),
                                )
                                .when_some(
                                    repo.language.as_deref().filter(|s| !s.trim().is_empty()),
                                    |r, lang| {
                                        r.child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .size(px(7.0))
                                                        .rounded_full()
                                                        .bg(lang_dot
                                                            .unwrap_or(palette.text_tertiary)),
                                                )
                                                .child(div().truncate().child(lang.to_string())),
                                        )
                                    },
                                ),
                        )
                        .child(
                            InstallActionButton::new(
                                ("dev-cat-action", ix),
                                repo.id.clone(),
                                repo.name.clone(),
                                repo.platforms.clone(),
                                install_status,
                            )
                            .on_open_detail(move |id, _, cx| {
                                let _ = weak_open.update(cx, |m, cx| {
                                    m.open_repo_detail(id.to_string(), cx);
                                });
                            })
                            .on_quick_install(move |id, _, cx| {
                                st_install.update(cx, |s, cx| {
                                    s.install_app_with_options(id, None, None, false, cx);
                                });
                            })
                            .on_launch(move |id, _, cx| {
                                st_launch.update(cx, |s, cx| {
                                    s.launch_app(id, cx);
                                });
                            }),
                        ),
                )
                .into_any_element()
        })
        .collect();

    let single_card = cards.len() == 1;
    let mut rows: Vec<AnyElement> = Vec::new();
    if single_card {
        rows.push(h_flex().w_full().children(cards).into_any_element());
    } else {
        let mut iter = cards.into_iter();
        loop {
            let chunk: Vec<AnyElement> = iter.by_ref().take(2).collect();
            if chunk.is_empty() {
                break;
            }
            let missing = 2usize.saturating_sub(chunk.len());
            let mut row = h_flex().w_full().gap(px(8.0)).children(chunk);
            for _ in 0..missing {
                row = row.child(div().flex_1().min_w_0());
            }
            rows.push(row.into_any_element());
        }
    }

    v_flex()
        .w_full()
        .gap(px(10.0))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    Icon::new(YeziIcon::Package)
                        .size(px(15.0))
                        .text_color(palette.text_secondary),
                )
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(t(locale, "developer_profile.cataloged_section")),
                )
                .child(CountBadge::new(cataloged.len())),
        )
        .child(v_flex().w_full().gap(px(8.0)).children(rows))
        .into_any_element()
}

/// 「其他公开仓库」列表渲染输入。
pub struct PublicReposListProps<'a> {
    pub others_len: usize,
    pub visible: Rc<Vec<DeveloperRepoItem>>,
    pub revision: u64,
    pub has_forks: bool,
    pub has_cataloged: bool,
    pub repos_truncated: bool,
    pub public_repos: u64,
    pub total_fetched_count: usize,
    pub search_input: &'a Entity<InputState>,
    pub filter_opts: &'a OtherReposFilterOptions,
}

pub fn render_public_repos_list(
    state: PublicReposListProps<'_>,
    cx: &mut Context<DeveloperProfileModal>,
) -> AnyElement {
    let PublicReposListProps {
        others_len,
        visible,
        revision,
        has_forks,
        has_cataloged,
        repos_truncated,
        public_repos,
        total_fetched_count,
        search_input,
        filter_opts,
    } = state;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    if others_len == 0 && !repos_truncated {
        return div().into_any_element();
    }

    let show_search = others_len >= 6;
    let now_secs = crate::utils::time::now_epoch_secs();
    let section_title = if has_cataloged {
        t(locale, "developer_profile.other_repos_section")
    } else {
        t(locale, "developer_profile.all_repos_section")
    };
    let weak_entity = cx.weak_entity();
    let truncated = is_repos_list_truncated(repos_truncated, public_repos, total_fetched_count);
    let visible_len = visible.len();

    let rows = (visible_len != 0).then(|| {
        let keys = visible.clone();
        let weak_entity = weak_entity.clone();
        Viewport::new(
            "dev-public-repo-viewport",
            visible_len,
            px(42.),
            move |ix, _, _, cx| {
                let repo = &visible[ix];
                let theme = YeziTheme::global(cx);
                let palette = &theme.palette;
                crate::frame_trace::count("28.developer.row");
                let repo_id = repo.id.clone();
                let row_target = weak_entity.clone();
                let repo_url = repo.html_url.clone();
                let pushed_label =
                    format_relative_push_time(repo.pushed_at.as_deref(), locale, now_secs);
                let lang_dot = language_color(repo.language.as_deref());

                h_flex()
                    .id(SharedString::from(format!(
                        "dev-other-repo-row-{}",
                        repo.id
                    )))
                    .debug_selector(|| format!("dev-other-repo-row-{ix}"))
                    .card_focus(palette.focus_ring, repo.name.clone())
                    .w_full()
                    .px(px(16.0))
                    .py(px(12.0))
                    .gap(px(12.0))
                    .items_center()
                    .justify_between()
                    .when(ix + 1 < visible_len, |row| {
                        row.border_b_1().border_color(palette.border_subtle)
                    })
                    .cursor_pointer()
                    .hover(|s| s.bg(palette.bg_hover))
                    .on_click(move |_, _, cx| {
                        let _ = row_target
                            .update(cx, |this, cx| this.open_repo_detail(repo_id.clone(), cx));
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(4.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_color(palette.text_primary)
                                            .text_size(theme.typography.base)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .child(repo.name.clone()),
                                    )
                                    .when(repo.is_archived, |r| {
                                        r.child(StatusTag::new(t(
                                            locale,
                                            "developer_profile.tag_archived",
                                        )))
                                    })
                                    .when(repo.is_fork, |r| {
                                        r.child(StatusTag::new(t(
                                            locale,
                                            "developer_profile.tag_fork",
                                        )))
                                    }),
                            )
                            .when_some(
                                repo.description.as_deref().filter(|s| !s.trim().is_empty()),
                                |col, desc| {
                                    col.child(
                                        div()
                                            .w_full()
                                            .truncate()
                                            .text_color(palette.text_secondary)
                                            .text_size(theme.typography.sm)
                                            .child(desc.to_string()),
                                    )
                                },
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(12.0))
                                    .flex_wrap()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .when_some(
                                        repo.language.as_deref().filter(|s| !s.trim().is_empty()),
                                        |row, lang| {
                                            row.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(div().size(px(7.0)).rounded_full().bg(
                                                        lang_dot.unwrap_or(palette.text_tertiary),
                                                    ))
                                                    .child(lang.to_string()),
                                            )
                                        },
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .font_features(
                                                crate::components::count_badge::tabular_nums(),
                                            )
                                            .child(
                                                Icon::new(YeziIcon::Star)
                                                    .size(px(11.0))
                                                    .text_color(palette.text_tertiary),
                                            )
                                            .child(format_stars(repo.stars)),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .font_features(
                                                crate::components::count_badge::tabular_nums(),
                                            )
                                            .child(Icon::new(YeziIcon::GitFork).size(px(11.0)))
                                            .child(repo.forks.to_string()),
                                    )
                                    .when_some(
                                        repo.license.as_deref().filter(|s| !s.trim().is_empty()),
                                        |row, lic| {
                                            row.child(
                                                h_flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .child(
                                                        Icon::new(YeziIcon::Scale).size(px(11.0)),
                                                    )
                                                    .child(lic.to_string()),
                                            )
                                        },
                                    )
                                    .when_some(pushed_label, |row, pushed| {
                                        row.child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(Icon::new(YeziIcon::Clock).size(px(11.0)))
                                                .child(pushed),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        Button::new(("dev-other-open-ext", ix))
                            .ghost()
                            .xsmall()
                            .compact()
                            .icon(Icon::new(YeziIcon::ExternalLink).size(px(13.0)))
                            .tooltip(SharedString::from(t(
                                locale,
                                "developer_profile.open_github",
                            )))
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                crate::utils::external::open_external_url_in_background(
                                    &repo_url, cx,
                                );
                            }),
                    )
                    .into_any_element()
            },
        )
        .within_modal()
        .variable_height()
        .revision(revision)
        .keyed(move |i| keys[i].id.clone())
    });

    v_flex()
        .w_full()
        .gap(px(10.0))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .flex_wrap()
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_wrap()
                        .child(
                            Icon::new(YeziIcon::FolderOpen)
                                .size(px(15.0))
                                .text_color(palette.text_secondary),
                        )
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.md)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(section_title),
                        )
                        .child(CountBadge::new(visible_len))
                        .when(truncated, |row| {
                            let count_str = total_fetched_count.to_string();
                            row.child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_tertiary)
                                    .child(t_args(
                                        locale,
                                        "developer_profile.truncated_hint",
                                        &[("count", &count_str)],
                                    )),
                            )
                        }),
                )
                .child(
                    // 工具栏顺序（对齐 Tauri）：Sort → Search（>=6）→ Include Forks
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_wrap()
                        .child({
                            let weak = weak_entity.clone();
                            let active_key = match filter_opts.sort_by {
                                DeveloperRepoSort::Updated => "updated",
                                DeveloperRepoSort::Stars => "stars",
                            };
                            SegmentedControl::new(
                                "dev-repos-sort-seg",
                                active_key,
                                vec![
                                    SegmentedOption::new(
                                        "updated",
                                        t(locale, "developer_profile.sort_updated"),
                                    ),
                                    SegmentedOption::new(
                                        "stars",
                                        t(locale, "developer_profile.sort_stars"),
                                    ),
                                ],
                                move |next, _, cx| {
                                    let sort = if *next == "stars" {
                                        DeveloperRepoSort::Stars
                                    } else {
                                        DeveloperRepoSort::Updated
                                    };
                                    let _ = weak.update(cx, |modal, cx| {
                                        modal.set_sort_by(sort, cx);
                                    });
                                },
                            )
                            .size(SegmentedSize::Compact)
                            .variant(SegmentedVariant::Inset)
                        })
                        .when(show_search, |row| {
                            row.child(
                                div().w(px(184.0)).child(
                                    Input::new(search_input)
                                        .h(px(30.0))
                                        .prefix(
                                            Icon::new(YeziIcon::Search)
                                                .size(px(13.0))
                                                .text_color(palette.text_tertiary),
                                        )
                                        .cleanable(true),
                                ),
                            )
                        })
                        .when(has_forks, |row| {
                            let active = filter_opts.include_forks;
                            row.child(
                                h_flex()
                                    .id("dev-repos-include-forks")
                                    .card_focus(
                                        palette.focus_ring,
                                        t(locale, "developer_profile.include_forks"),
                                    )
                                    .aria_toggled(active.into())
                                    .h(px(30.0))
                                    .px(px(8.0))
                                    .gap(px(5.0))
                                    .items_center()
                                    .rounded(theme.radii.sm)
                                    .border_1()
                                    .border_color(if active {
                                        palette.border_highlight
                                    } else {
                                        palette.btn_secondary_border
                                    })
                                    .bg(if active {
                                        palette.bg_fill_control_hover
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(if active {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_hover).text_color(palette.text_primary)
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_include_forks(cx);
                                    }))
                                    .child(Icon::new(YeziIcon::GitFork).size(px(12.0)))
                                    .child(t(locale, "developer_profile.include_forks"))
                                    .reveal_on_focus(),
                            )
                        }),
                ),
        )
        .child(if let Some(rows) = rows {
            v_flex()
                .w_full()
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .overflow_hidden()
                .child(rows)
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .py(px(28.0))
                .px(px(16.0))
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .rounded(theme.radii.lg)
                .border_1()
                .border_dashed()
                .border_color(palette.border_default)
                .child(
                    div()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_tertiary)
                        .child(t(locale, "developer_profile.filter_empty_title")),
                )
                .child(
                    Button::new("dev-repos-reset-filters")
                        .secondary()
                        .small()
                        .h(px(28.0))
                        .label(SharedString::from(t(
                            locale,
                            "developer_profile.reset_filters",
                        )))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_filters(window, cx);
                        })),
                )
                .into_any_element()
        })
        .into_any_element()
}
