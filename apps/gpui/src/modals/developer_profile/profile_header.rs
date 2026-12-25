//! `DeveloperProfileModal` 头部档案：72px 头像、账户角色、OAuth 关注/取关、离线降级横幅与语言分布条
//! （1:1 对齐 Tauri `ProfileHeader.tsx`）。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{format_stars, CachedAvatar, InlineNotice, StatusBanner};
use crate::i18n::{t, Locale};
use crate::modals::developer_profile::model::{
    account_role_i18n_key, compute_language_breakdown, compute_total_stars,
    is_followable_account_type,
};
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::modals::modal_icon_button;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, transparent_black, AnyElement, Context,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use yezi_core::models::homepage::normalize_http_homepage;
use yezi_core::models::{DeveloperProfile, GitHubAccountType};

pub struct FollowUiState<'a> {
    pub is_logged_in: bool,
    pub is_self: bool,
    pub missing_org_scope: bool,
    pub is_following: bool,
    pub checking: bool,
    pub pending: bool,
    pub error: Option<&'a str>,
    pub follower_delta: i64,
}

fn normalize_blog_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = if trimmed
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
        || trimmed
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    normalize_http_homepage(&candidate)
}

fn render_role_tag(account_type: GitHubAccountType, label: &str, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    let base = h_flex()
        .flex_shrink_0()
        .h(px(18.0))
        .px(px(6.0))
        .items_center()
        .rounded(theme.radii.xs)
        .text_size(theme.typography.xs)
        .font_weight(FONT_WEIGHT_MEDIUM);
    match account_type {
        GitHubAccountType::Bot => base
            .bg(palette.bg_fill_control)
            .text_color(palette.text_tertiary)
            .font_family(theme.mono_font_family.clone())
            .child(label.to_string())
            .into_any_element(),
        GitHubAccountType::Mannequin => base
            .bg(transparent_black())
            .border_1()
            .border_dashed()
            .border_color(palette.border_default)
            .text_color(palette.text_tertiary)
            .child(label.to_string())
            .into_any_element(),
        GitHubAccountType::Enterprise => base
            .bg(palette.bg_fill_control)
            .border_1()
            .border_color(palette.border_highlight)
            .text_color(palette.text_primary)
            .child(label.to_string())
            .into_any_element(),
        _ => base
            .bg(palette.bg_fill_control)
            .text_color(palette.text_tertiary)
            .child(label.to_string())
            .into_any_element(),
    }
}

pub fn render_profile_header(
    profile: &DeveloperProfile,
    follow: FollowUiState<'_>,
    cx: &mut Context<DeveloperProfileModal>,
) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let total_stars = compute_total_stars(&profile.repos);
    let lang_segments = compute_language_breakdown(&profile.repos, 5);
    let raw_blog = profile
        .blog
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let blog_url = raw_blog.as_deref().and_then(normalize_blog_url);
    let is_offline = profile.is_offline_fallback;
    let role_key = account_role_i18n_key(profile.account_type);
    let is_followable = is_followable_account_type(profile.account_type);
    let show_follow = is_followable && !follow.is_self;
    let is_org = profile.account_type == GitHubAccountType::Organization;
    let follow_interactive = follow.is_logged_in && !is_offline && !follow.missing_org_scope;
    let follow_disabled =
        !follow.is_logged_in || follow.checking || follow.pending || !follow_interactive;

    let follow_tip: SharedString = if !follow.is_logged_in {
        t(locale, "developer_profile.follow_login_hint").into()
    } else if is_offline {
        t(locale, "developer_profile.offline_notice").into()
    } else if follow.missing_org_scope {
        t(locale, "developer_profile.follow_org_scope_hint").into()
    } else if follow.is_following {
        t(locale, "developer_profile.unfollow_hint").into()
    } else if is_org {
        t(locale, "developer_profile.follow_org_hint").into()
    } else {
        t(locale, "developer_profile.follow_hint").into()
    };

    let display_followers = (profile.followers as i64 + follow.follower_delta).max(0) as u64;
    let github_url = profile.html_url.clone();
    let display_name = profile
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&profile.login)
        .to_string();

    let show_followers_stat = !is_offline && is_followable;
    let show_stars_stat = total_stars > 0;

    let divider = || {
        div()
            .w(px(1.0))
            .h(px(12.0))
            .bg(palette.border_subtle)
            .flex_shrink_0()
    };

    div()
        .relative()
        .w_full()
        .px(px(20.0))
        .py(px(16.0))
        .child(
            h_flex()
                .w_full()
                .pr(px(40.0))
                .items_start()
                .gap(px(16.0))
                .child(
                    div()
                        .rounded_full()
                        .border_1()
                        .border_color(palette.border_subtle)
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(
                            CachedAvatar::new(profile.login.clone(), px(72.0)).maybe_src_url(
                                (!profile.avatar_url.trim().is_empty())
                                    .then_some(profile.avatar_url.as_str()),
                            ),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(6.0))
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .gap(px(10.0))
                                .flex_wrap()
                                .child(
                                    h_flex()
                                        .items_baseline()
                                        .gap(px(8.0))
                                        .flex_wrap()
                                        .child(
                                            div()
                                                .text_color(palette.text_primary)
                                                .text_size(theme.typography.xl)
                                                .font_weight(FONT_WEIGHT_SEMIBOLD)
                                                .child(display_name),
                                        )
                                        .child(
                                            div()
                                                .text_color(palette.text_tertiary)
                                                .text_size(theme.typography.base)
                                                .child(format!("@{}", profile.login)),
                                        )
                                        .when_some(role_key, |row, key| {
                                            row.child(render_role_tag(
                                                profile.account_type,
                                                t(locale, key),
                                                theme,
                                            ))
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(show_follow, |row| {
                                            let label: SharedString =
                                                if follow_interactive && follow.is_following {
                                                    t(locale, "developer_profile.following").into()
                                                } else {
                                                    t(locale, "developer_profile.follow").into()
                                                };
                                            let btn = Button::new("dev-profile-follow-btn")
                                                .small()
                                                .h(px(28.0))
                                                .disabled(follow_disabled)
                                                .icon(
                                                    Icon::new(
                                                        if follow_interactive && follow.is_following
                                                        {
                                                            YeziIcon::UserCheck
                                                        } else {
                                                            YeziIcon::UserPlus
                                                        },
                                                    )
                                                    .size(px(12.0)),
                                                )
                                                .label(label)
                                                .tooltip(follow_tip)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.handle_follow_click(cx);
                                                }));
                                            row.child(
                                                if follow_interactive && !follow.is_following {
                                                    btn.primary()
                                                } else {
                                                    btn.secondary()
                                                },
                                            )
                                        })
                                        .when(!github_url.trim().is_empty(), |row| {
                                            let url = github_url.clone();
                                            row.child(
                                                Button::new("dev-profile-open-github")
                                                    .secondary()
                                                    .small()
                                                    .h(px(28.0))
                                                    .child(
                                                        h_flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child("GitHub")
                                                            .child(
                                                                Icon::new(YeziIcon::ExternalLink)
                                                                    .size(px(12.0)),
                                                            ),
                                                    )
                                                    .on_click(move |_, _, cx| {
                                                        crate::utils::external::open_external_url_in_background(&url, cx);
                                                    }),
                                            )
                                        }),
                                ),
                        )
                        .when_some(
                            profile
                                .bio
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty()),
                            |col, bio| {
                                col.child(
                                    div()
                                        .text_color(palette.text_secondary)
                                        .text_size(theme.typography.base)
                                        .line_height(relative(1.5))
                                        .line_clamp(2)
                                        .text_ellipsis()
                                        .overflow_hidden()
                                        .child(bio.to_string()),
                                )
                            },
                        )
                        .child(
                            // 公司 / 地点 / 博客
                            h_flex()
                                .items_center()
                                .gap(px(12.0))
                                .flex_wrap()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_tertiary)
                                .when_some(
                                    profile.company.as_deref().filter(|s| !s.trim().is_empty()),
                                    |row, company| {
                                        row.child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(
                                                    Icon::new(YeziIcon::Building2).size(px(12.0)),
                                                )
                                                .child(company.to_string()),
                                        )
                                    },
                                )
                                .when_some(
                                    profile.location.as_deref().filter(|s| !s.trim().is_empty()),
                                    |row, loc| {
                                        row.child(
                                            h_flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(Icon::new(YeziIcon::MapPin).size(px(12.0)))
                                                .child(loc.to_string()),
                                        )
                                    },
                                )
                                .when_some(blog_url.zip(raw_blog), |row, (url, disp)| {
                                    row.child(
                                        h_flex()
                                            .id("dev-profile-blog-link")
                                            .text_focus(palette.focus_ring, disp.clone())
                                            .rounded(theme.radii.xs)
                                            .items_center()
                                            .gap(px(4.0))
                                            .text_color(palette.text_secondary)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.text_color(palette.text_primary).underline()
                                            })
                                            .on_click(move |_, _, cx| {
                                                crate::utils::external::open_external_url_in_background(&url, cx);
                                            })
                                            .child(Icon::new(YeziIcon::Link).size(px(12.0)))
                                            .child(div().max_w(px(240.0)).truncate().child(disp)),
                                    )
                                }),
                        )
                        .child(
                            // 3 项统计栏：Repos · Followers（按条件）· Total Stars（按条件）
                            h_flex()
                                .items_center()
                                .gap(px(16.0))
                                .flex_wrap()
                                .child(stat_chip(
                                    profile.public_repos.to_string(),
                                    t(locale, "developer_profile.stat_repos"),
                                    theme,
                                ))
                                .when(show_followers_stat, |row| {
                                    row.child(divider()).child(stat_chip(
                                        display_followers.to_string(),
                                        t(locale, "developer_profile.stat_followers"),
                                        theme,
                                    ))
                                })
                                .when(show_stars_stat, |row| {
                                    row.child(divider()).child(stat_chip(
                                        format_stars(total_stars),
                                        t(locale, "developer_profile.stat_stars"),
                                        theme,
                                    ))
                                }),
                        )
                        .when(is_offline, |col| {
                            col.child(
                                StatusBanner::new(
                                    NoticeTone::Warning,
                                    t(locale, "developer_profile.offline_notice"),
                                )
                                .icon(YeziIcon::WifiOff),
                            )
                        })
                        .when_some(follow.error, |col, err| {
                            col.child(InlineNotice::new(NoticeTone::Error, err.to_string()))
                        })
                        .when(!lang_segments.is_empty(), |col| {
                            let total_count: usize = lang_segments.iter().map(|s| s.count).sum();
                            let bar_segments: Vec<AnyElement> = lang_segments
                                .iter()
                                .enumerate()
                                .map(|(ix, seg)| {
                                    let frac = if total_count > 0 {
                                        (seg.count as f32 / total_count as f32).max(0.03)
                                    } else {
                                        0.0
                                    };
                                    let color = seg.color.unwrap_or(palette.border_highlight);
                                    div()
                                        .id(("dev-lang-bar-seg", ix))
                                        .h_full()
                                        .flex_grow(1.0)
                                        .w(relative(frac))
                                        .bg(color)
                                        .into_any_element()
                                })
                                .collect();

                            let legend_items: Vec<AnyElement> = lang_segments
                                .iter()
                                .enumerate()
                                .map(|(ix, seg)| {
                                    let label = seg.language.clone().unwrap_or_else(|| {
                                        t(locale, "developer_profile.lang_other").to_string()
                                    });
                                    let color = seg.color.unwrap_or(palette.text_tertiary);
                                    h_flex()
                                        .id(("dev-lang-legend", ix))
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(theme.typography.xs)
                                        .child(div().size(px(7.0)).rounded_full().bg(color))
                                        .child(
                                            div()
                                                .text_color(palette.text_secondary)
                                                .child(label),
                                        )
                                        .child(
                                            div()
                                                .text_color(palette.text_tertiary)
                                                .font_features(
                                                    crate::components::count_badge::tabular_nums(),
                                                )
                                                .child(format!("{}%", seg.percent)),
                                        )
                                        .into_any_element()
                                })
                                .collect();

                            col.child(
                                v_flex()
                                    .w_full()
                                    .mt(px(4.0))
                                    .gap(px(6.0))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .h(px(4.0))
                                            .rounded(theme.radii.pill)
                                            .overflow_hidden()
                                            .bg(palette.bg_input)
                                            .gap(px(1.0))
                                            .children(bar_segments),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .flex_wrap()
                                            .gap(px(12.0))
                                            .children(legend_items),
                                    ),
                            )
                        }),
                ),
        )
        .child(
            // 右上角锚定 28×28 关闭按钮（top: 16px, right: 20px）
            div()
                .absolute()
                .top(px(16.0))
                .right(px(20.0))
                .child(
                    modal_icon_button(
                        "dev-profile-close-btn",
                        t(locale, "developer_profile.close"),
                        YeziIcon::X,
                        palette.text_secondary,
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
                ),
        )
        .into_any_element()
}

fn stat_chip(value: String, label: &str, theme: &YeziTheme) -> AnyElement {
    let palette = &theme.palette;
    h_flex()
        .items_baseline()
        .gap(px(4.0))
        .child(
            div()
                .text_size(theme.typography.md)
                .text_color(palette.text_primary)
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .font_features(crate::components::count_badge::tabular_nums())
                .child(value),
        )
        .child(
            div()
                .text_size(theme.typography.xs)
                .text_color(palette.text_tertiary)
                .child(label.to_string()),
        )
        .into_any_element()
}
