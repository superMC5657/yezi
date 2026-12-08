//! `DeveloperProfileModal` 头部档案：头像、账户角色、OAuth 关注/取关、离线降级横幅与语言分布条。

use crate::assets::YeziIcon;
use crate::components::{CachedAvatar, InlineNotice, StatusBanner, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::AppDetailModal;
use crate::modals::developer_profile::model::{
    account_role_i18n_key, compute_language_breakdown, compute_total_stars,
    is_followable_account_type,
};
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::resolve_external_homepage_url;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use yezi_core::models::{DeveloperProfile, GitHubAccountType};

pub struct FollowUiState<'a> {
    pub is_logged_in: bool,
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
    resolve_external_homepage_url(Some(&candidate), "")
}

pub fn render_profile_header(
    profile: &DeveloperProfile,
    follow: FollowUiState<'_>,
    selected_lang: Option<&str>,
    cx: &mut Context<DeveloperProfileModal>,
) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let total_stars = compute_total_stars(&profile.repos);
    let lang_segments = compute_language_breakdown(&profile.repos, 5);
    let blog_url = profile.blog.as_deref().and_then(normalize_blog_url);
    let is_offline = profile.is_offline_fallback;
    let role_key = account_role_i18n_key(profile.account_type);
    let show_follow = is_followable_account_type(profile.account_type);
    let is_org = profile.account_type == GitHubAccountType::Organization;
    let follow_interactive = follow.is_logged_in && !is_offline && !follow.missing_org_scope;
    let follow_disabled =
        follow.checking || follow.pending || (follow.is_logged_in && !follow_interactive);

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

    v_flex()
        .w_full()
        .px(px(20.0))
        .py(px(16.0))
        .gap(px(12.0))
        .when(is_offline, |col| {
            col.child(
                StatusBanner::new(
                    NoticeTone::Warning,
                    t(locale, "developer_profile.offline_notice"),
                )
                .icon(YeziIcon::WifiOff),
            )
        })
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(16.0))
                .child(
                    CachedAvatar::new(profile.login.clone(), px(68.0)).maybe_src_url(
                        (!profile.avatar_url.trim().is_empty())
                            .then_some(profile.avatar_url.as_str()),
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
                                        .items_center()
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
                                                .text_size(theme.typography.sm)
                                                .child(format!("@{}", profile.login)),
                                        )
                                        .when_some(role_key, |row, key| {
                                            row.child(StatusTag::new(t(locale, key)))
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
                                                    .size(px(13.0)),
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
                                                    .icon(
                                                        Icon::new(YeziIcon::ExternalLink)
                                                            .size(px(12.0)),
                                                    )
                                                    .label("GitHub")
                                                    .on_click(move |_, _, cx| {
                                                        AppDetailModal::open_external(&url, cx);
                                                    }),
                                            )
                                        })
                                        .child(
                                            Button::new("dev-profile-close-btn")
                                                .ghost()
                                                .xsmall()
                                                .compact()
                                                .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                                                .tooltip(SharedString::from(t(
                                                    locale,
                                                    "developer_profile.close",
                                                )))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.close(cx);
                                                })),
                                        ),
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
                                        .text_size(theme.typography.sm)
                                        .line_height(relative(1.45))
                                        .child(bio.to_string()),
                                )
                            },
                        )
                        .child(
                            // 公司 / 地点 / 博客 + 统计指标
                            h_flex()
                                .items_center()
                                .gap(px(12.0))
                                .flex_wrap()
                                .text_size(theme.typography.xs)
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
                                .when_some(blog_url, |row, blog| {
                                    let disp = blog.clone();
                                    row.child(
                                        div()
                                            .id("dev-profile-blog-link")
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(palette.text_primary))
                                            .on_click(move |_, _, cx| {
                                                AppDetailModal::open_external(&blog, cx);
                                            })
                                            .child(Icon::new(YeziIcon::Link).size(px(12.0)))
                                            .child(disp),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(14.0))
                                .flex_wrap()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_secondary)
                                .child(stat_chip(
                                    profile.public_repos,
                                    t(locale, "developer_profile.stat_repos"),
                                    palette.text_primary,
                                ))
                                .child(stat_chip(
                                    display_followers,
                                    t(locale, "developer_profile.stat_followers"),
                                    palette.text_primary,
                                ))
                                .child(stat_chip(
                                    profile.following,
                                    t(locale, "modal_copy.stat_following"),
                                    palette.text_primary,
                                ))
                                .child(stat_chip(
                                    total_stars,
                                    t(locale, "developer_profile.stat_stars"),
                                    palette.text_primary,
                                )),
                        )
                        .when_some(follow.error, |col, err| {
                            col.child(InlineNotice::new(NoticeTone::Error, err.to_string()))
                        }),
                ),
        )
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
                        .w(gpui::relative(frac))
                        .bg(color)
                        .into_any_element()
                })
                .collect();

            let legend_items: Vec<AnyElement> = lang_segments
                .iter()
                .enumerate()
                .map(|(ix, seg)| {
                    let label = seg
                        .language
                        .clone()
                        .unwrap_or_else(|| t(locale, "developer_profile.lang_other").to_string());
                    let color = seg.color.unwrap_or(palette.text_tertiary);
                    let is_selected = seg
                        .language
                        .as_deref()
                        .zip(selected_lang)
                        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
                    let lang_click = seg.language.clone();

                    h_flex()
                        .id(("dev-lang-legend", ix))
                        .items_center()
                        .gap(px(5.0))
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(theme.radii.xs)
                        .border_1()
                        .border_color(if is_selected {
                            palette.brand_primary
                        } else {
                            gpui::transparent_black()
                        })
                        .bg(if is_selected {
                            palette.brand_subtle
                        } else {
                            gpui::transparent_black()
                        })
                        .when(lang_click.is_some(), |d| {
                            let target = lang_click.clone();
                            d.cursor_pointer()
                                .hover(|s| s.bg(palette.bg_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(l) = &target {
                                        this.toggle_language_filter(l, cx);
                                    }
                                }))
                        })
                        .child(div().size(px(8.0)).rounded_full().bg(color))
                        .child(
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(if is_selected {
                                    palette.text_primary
                                } else {
                                    palette.text_secondary
                                })
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .child(format!("{label} {}%", seg.percent)),
                        )
                        .into_any_element()
                })
                .collect();

            col.child(
                v_flex()
                    .w_full()
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(6.0))
                            .rounded(theme.radii.pill)
                            .overflow_hidden()
                            .bg(palette.bg_hover)
                            .gap(px(1.0))
                            .children(bar_segments),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap(px(8.0))
                            .children(legend_items),
                    ),
            )
        })
        .into_any_element()
}

fn stat_chip(value: u64, label: &str, value_color: gpui::Hsla) -> AnyElement {
    h_flex()
        .items_center()
        .gap(px(4.0))
        .child(
            div()
                .text_color(value_color)
                .font_weight(FONT_WEIGHT_SEMIBOLD)
                .child(value.to_string()),
        )
        .child(div().child(label.to_string()))
        .into_any_element()
}

#[allow(dead_code)]
fn _keep_t_args() {
    let _ = t_args;
}
