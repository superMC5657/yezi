//! `DeveloperProfileModal` 双仓库分区：已收录应用网格（`CatalogedAppsGrid`）与公开仓库筛选列表（`PublicReposList`）。

use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, CountBadge, EmptyState, SegmentedControl, SegmentedOption,
    SegmentedSize, SegmentedVariant, StarTag, StatusBanner, StatusTag, VerifiedBadge,
    VerifiedBadgeSize, VerifiedBadgeVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::AppDetailModal;
use crate::modals::developer_profile::model::{
    filter_and_sort_other_repos, format_relative_push_time, is_repos_list_truncated,
    language_color, DeveloperRepoSort, OtherReposFilterOptions,
};
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::stores::{is_local_image_path, is_remote_http_url, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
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
    let icon_store = app_store.read(cx).icon_store();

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
                if is_remote_http_url(icon) {
                    frame = frame.remote_url_hint(icon.to_string());
                } else {
                    let p = PathBuf::from(icon);
                    if is_local_image_path(&p) {
                        frame = frame.local_path(Some(p));
                    }
                }
            }

            let is_installed = app_store.read(cx).library.is_installed(&repo.id);

            v_flex()
                .id(("dev-cataloged-card", ix))
                .w(px(236.0))
                .flex_grow(1.0)
                .p(px(12.0))
                .gap(px(8.0))
                .rounded(theme.radii.md)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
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
                        .gap(px(10.0))
                        .child(frame)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.0))
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(palette.text_primary)
                                                .text_size(theme.typography.sm)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(repo.name.clone()),
                                        )
                                        .when(repo.is_verified, |r| {
                                            r.child(
                                                VerifiedBadge::new(VerifiedBadgeVariant::Verified)
                                                    .size(VerifiedBadgeSize::Sm),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(StarTag::new(repo.stars))
                                        .when(is_installed, |r| {
                                            r.child(
                                                StatusTag::new(t(locale, "app.installed"))
                                                    .tone(NoticeTone::Success),
                                            )
                                        }),
                                ),
                        ),
                )
                .when_some(
                    repo.description.as_deref().filter(|s| !s.trim().is_empty()),
                    |col, desc| {
                        col.child(
                            div()
                                .text_color(palette.text_secondary)
                                .text_size(theme.typography.xs)
                                .line_height(relative(1.4))
                                .child(desc.to_string()),
                        )
                    },
                )
                .into_any_element()
        })
        .collect();

    v_flex()
        .w_full()
        .gap(px(10.0))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.md)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(t(locale, "developer_profile.cataloged_section")),
                )
                .child(CountBadge::new(cataloged.len())),
        )
        .child(h_flex().w_full().flex_wrap().gap(px(8.0)).children(cards))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render_public_repos_list(
    others: &[DeveloperRepoItem],
    has_cataloged: bool,
    repos_truncated: bool,
    public_repos: u64,
    total_fetched_count: usize,
    html_url: &str,
    search_input: &Entity<InputState>,
    filter_opts: &OtherReposFilterOptions,
    cx: &mut Context<DeveloperProfileModal>,
) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    if others.is_empty() && !repos_truncated {
        return div().into_any_element();
    }

    let visible = filter_and_sort_other_repos(others, filter_opts);
    let has_forks = others.iter().any(|r| r.is_fork);
    let has_archived = others.iter().any(|r| r.is_archived);
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let section_title = if has_cataloged {
        t(locale, "developer_profile.other_repos_section")
    } else {
        t(locale, "developer_profile.all_repos_section")
    };
    let weak_entity = cx.weak_entity();
    let truncated = is_repos_list_truncated(repos_truncated, public_repos, total_fetched_count);

    let rows: Vec<AnyElement> = visible
        .iter()
        .enumerate()
        .map(|(ix, repo)| {
            let repo_id = repo.id.clone();
            let repo_url = repo.html_url.clone();
            let pushed_label =
                format_relative_push_time(repo.pushed_at.as_deref(), locale, now_secs);
            let lang_dot = language_color(repo.language.as_deref());

            h_flex()
                .id(("dev-other-repo-row", ix))
                .w_full()
                .px(px(12.0))
                .py(px(10.0))
                .gap(px(10.0))
                .items_center()
                .justify_between()
                .rounded(theme.radii.md)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.card_bg_subtle)
                .cursor_pointer()
                .hover(|s| {
                    s.bg(palette.bg_hover)
                        .border_color(palette.border_highlight)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_repo_detail(repo_id.clone(), cx);
                }))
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
                                        .text_size(theme.typography.sm)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .child(repo.name.clone()),
                                )
                                .when(repo.is_archived, |r| {
                                    r.child(
                                        StatusTag::new(t(locale, "developer_profile.tag_archived"))
                                            .tone(NoticeTone::Warning),
                                    )
                                })
                                .when(repo.is_fork, |r| {
                                    r.child(StatusTag::new(t(locale, "developer_profile.tag_fork")))
                                }),
                        )
                        .when_some(
                            repo.description.as_deref().filter(|s| !s.trim().is_empty()),
                            |col, desc| {
                                col.child(
                                    div()
                                        .text_color(palette.text_secondary)
                                        .text_size(theme.typography.xs)
                                        .line_height(relative(1.4))
                                        .child(desc.to_string()),
                                )
                            },
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(10.0))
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
                                                .child(
                                                    div()
                                                        .size(px(8.0))
                                                        .rounded_full()
                                                        .bg(lang_dot
                                                            .unwrap_or(palette.text_tertiary)),
                                                )
                                                .child(lang.to_string()),
                                        )
                                    },
                                )
                                .child(StarTag::new(repo.stars))
                                .when(repo.forks > 0, |row| {
                                    row.child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .child(Icon::new(YeziIcon::GitFork).size(px(11.0)))
                                            .child(repo.forks.to_string()),
                                    )
                                })
                                .when_some(
                                    repo.license.as_deref().filter(|s| !s.trim().is_empty()),
                                    |row, lic| {
                                        row.child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .child(Icon::new(YeziIcon::Scale).size(px(11.0)))
                                                .child(lic.to_string()),
                                        )
                                    },
                                )
                                .when_some(pushed_label, |row, pushed| {
                                    row.child(
                                        h_flex()
                                            .items_center()
                                            .gap(px(3.0))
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
                            AppDetailModal::open_external(&repo_url, cx);
                        }),
                )
                .into_any_element()
        })
        .collect();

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
                        .child(
                            div()
                                .text_color(palette.text_primary)
                                .text_size(theme.typography.md)
                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                .child(section_title),
                        )
                        .child(CountBadge::new(visible.len()))
                        .when_some(filter_opts.language_filter.clone(), |row, lf| {
                            row.child(StatusTag::new(lf).tone(NoticeTone::Info))
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .flex_wrap()
                        .child(
                            div()
                                .w(px(190.0))
                                .child(Input::new(search_input).small().cleanable(true)),
                        )
                        .when(has_forks, |row| {
                            let active = filter_opts.include_forks;
                            row.child(
                                Button::new("dev-repos-include-forks")
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::GitFork).size(px(12.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        "developer_profile.include_forks",
                                    )))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_include_forks(cx);
                                    }))
                                    .map(|b| if active { b.primary() } else { b.secondary() }),
                            )
                        })
                        .when(has_archived, |row| {
                            let active = filter_opts.exclude_archived;
                            row.child(
                                Button::new("dev-repos-exclude-archived")
                                    .xsmall()
                                    .compact()
                                    .icon(Icon::new(YeziIcon::Archive).size(px(12.0)))
                                    .label(SharedString::from(t(
                                        locale,
                                        "modal_copy.exclude_archived",
                                    )))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_exclude_archived(cx);
                                    }))
                                    .map(|b| if active { b.primary() } else { b.secondary() }),
                            )
                        })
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
                        }),
                ),
        )
        .child(if rows.is_empty() {
            EmptyState::new()
                .title(t(locale, "developer_profile.filter_empty_title"))
                .action(
                    Button::new("dev-repos-reset-filters")
                        .secondary()
                        .small()
                        .label(SharedString::from(t(
                            locale,
                            "developer_profile.reset_filters",
                        )))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_filters(window, cx);
                        })),
                )
                .into_any_element()
        } else {
            v_flex()
                .w_full()
                .gap(px(6.0))
                .children(rows)
                .into_any_element()
        })
        .when(truncated, |col| {
            let count_str = total_fetched_count.to_string();
            let hint = t_args(
                locale,
                "developer_profile.truncated_hint",
                &[("count", &count_str)],
            );
            let url = if html_url.trim().is_empty() {
                String::new()
            } else {
                format!("{html_url}?tab=repositories")
            };
            let mut banner = StatusBanner::new(NoticeTone::Info, hint);
            if !url.is_empty() {
                banner = banner.action(
                    Button::new("dev-repos-open-all-github")
                        .secondary()
                        .xsmall()
                        .compact()
                        .icon(Icon::new(YeziIcon::ExternalLink).size(px(12.0)))
                        .label(SharedString::from(t(
                            locale,
                            "developer_profile.open_github",
                        )))
                        .on_click(move |_, _, cx| {
                            AppDetailModal::open_external(&url, cx);
                        }),
                );
            }
            col.child(banner)
        })
        .into_any_element()
}

#[allow(dead_code)]
fn _keep_tooltip_and_weight(_: Tooltip) -> gpui::FontWeight {
    FONT_WEIGHT_MEDIUM
}
