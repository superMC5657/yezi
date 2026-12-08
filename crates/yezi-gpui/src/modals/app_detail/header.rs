//! `AppDetailModal` 顶栏：56×56 图标与 L1–L5 轮换徽章、认证徽标、开发者跳转、仓库/主页外链、收藏/关注/Star/移入/分享徽章与强刷控制。

use crate::assets::YeziIcon;
use crate::components::{
    is_app_cataloged, localized_category_label, resolve_move_in_state,
    resolve_verified_badge_variant, AppIcon, MoveInState, StarTag, StatusTag, VerifiedBadge,
    VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::stores::{
    is_local_image_path, is_remote_http_url, OpenModal, PlatformId, ViewFocus, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    build_app_repo_url, format_cached_time_hhmm, format_homepage_display, platform_icon,
    resolve_external_homepage_url,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, Context, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconCycleResult;

fn icon_level_name(locale: Locale, level: i32) -> SharedString {
    match level {
        1 => t(locale, "detail.icon_level_1").into(),
        2 => t(locale, "detail.icon_level_2").into(),
        3 => t(locale, "detail.icon_level_3").into(),
        4 => t(locale, "detail.icon_level_4").into(),
        5 => t(locale, "detail.icon_level_5").into(),
        _ => format!("L{level}").into(),
    }
}

fn next_cycle_hint(locale: Locale, cycle: Option<&IconCycleResult>) -> SharedString {
    let curr = cycle.map(|c| c.level).unwrap_or(2);
    let total = cycle.map(|c| c.total_levels).unwrap_or(5).max(1);
    let next = if !(1..=5).contains(&curr) {
        2
    } else {
        (curr % 5) + 1
    };
    let lvl_str = next.to_string();
    let total_str = total.to_string();
    let name = icon_level_name(locale, next);
    let suffix = format!(" · {name}");
    t_args(
        locale,
        "detail.icon_next_level_title",
        &[
            ("level", &lvl_str),
            ("name", &suffix),
            ("total", &total_str),
        ],
    )
    .into()
}

fn forge_icon(forge: Option<&str>) -> YeziIcon {
    match forge.map(|f| f.trim().to_ascii_lowercase()).as_deref() {
        Some("codeberg") => YeziIcon::ForgeCodeberg,
        Some("gitea") => YeziIcon::ForgeGitea,
        Some("gitlab") => YeziIcon::ForgeGitlab,
        _ => YeziIcon::ForgeGithub,
    }
}

/// 顶栏收录态：图标轮换结果携带的 `is_cataloged` 最新，其次详情显式字段，
/// 二者皆缺时按卡片层同一规则（`category != "external"`）兜底，不默认视为未收录。
pub(crate) fn resolve_header_cataloged(
    icon_cycle: Option<&IconCycleResult>,
    explicit: Option<bool>,
    category_fallback: bool,
) -> bool {
    icon_cycle
        .map(|c| c.is_cataloged)
        .or(explicit)
        .unwrap_or(category_fallback)
}

/// 顶栏图标来源：`(本地路径, 远程 URL, 是否强制字母徽标)`。
/// 轮换到 L5 或回退级别（`is_fallback`）却没有任何可用图片时，直接显示字母徽标。
pub(crate) fn resolve_header_icon(
    snap_icon: &str,
    icon_cycle: Option<&IconCycleResult>,
) -> (Option<PathBuf>, Option<String>, bool) {
    match icon_cycle {
        Some(c) if c.level == 5 => (None, None, true),
        Some(c) => {
            let local = c.path.clone().filter(|p| is_local_image_path(p));
            let remote = (!c.remote_url.trim().is_empty() && is_remote_http_url(&c.remote_url))
                .then(|| c.remote_url.clone());
            let force = c.is_fallback && local.is_none() && remote.is_none();
            (local, remote, force)
        }
        None => {
            let trimmed = snap_icon.trim();
            if is_remote_http_url(trimmed) {
                (None, Some(trimmed.to_string()), false)
            } else {
                let p = PathBuf::from(trimmed);
                let local = is_local_image_path(&p).then_some(p);
                (local, None, false)
            }
        }
    }
}

/// 详情头部渲染所需的交互状态切片。
pub struct DetailHeaderState<'a> {
    pub icon_cycle: Option<&'a IconCycleResult>,
    pub is_cycling_icon: bool,
    pub is_starred: bool,
    pub is_starring: bool,
    pub is_loading: bool,
    pub is_refreshing: bool,
    pub load_error: Option<&'a str>,
    pub target_alternatives: &'a [String],
}

pub fn render_detail_header(
    snap: &DetailSnapshot,
    state: DetailHeaderState<'_>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let DetailHeaderState {
        icon_cycle,
        is_cycling_icon,
        is_starred,
        is_starring,
        is_loading,
        is_refreshing,
        load_error,
        target_alternatives,
    } = state;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let store_ref = snap.app_store.read(cx);
    let key = canonical_lookup_id(&snap.id);
    let is_favorite = store_ref.library.favorite_ids.contains(&key);
    let is_watched = store_ref.library.watched_ids.contains(&key);
    let is_logged_in = store_ref.library.oauth_user.is_some();
    let is_custom_existing = store_ref.library.is_custom_or_moved_in(&snap.id);
    let is_moving_in = store_ref.library.moved_in_ids.contains(&key);
    let is_cataloged = resolve_header_cataloged(
        icon_cycle,
        snap.is_cataloged,
        is_app_cataloged(&snap.summary),
    );
    let icon_store = store_ref.icon_store();

    let (local_icon, remote_icon, force_badge) = resolve_header_icon(&snap.icon, icon_cycle);

    let mut icon_el = AppIcon::new(snap.name.clone())
        .app_id(snap.id.clone())
        .size(px(56.0))
        .radius(theme.radii.lg)
        .force_badge(force_badge);
    if let Some(store) = icon_store {
        icon_el = icon_el.icon_store(store);
    }
    if let Some(path) = local_icon {
        icon_el = icon_el.local_path(path);
    }
    if let Some(url) = remote_icon {
        icon_el = icon_el.remote_url_hint(url);
    }

    // L1–L5 图标轮换徽章（仅未收录且 cycle 已就绪或非加载中显示，点击切下一级别）
    let cycle_ready = !is_cataloged && !is_loading && !snap.owner.is_empty();
    let cycle_tooltip = next_cycle_hint(locale, icon_cycle);

    let icon_box = div()
        .id("detail-header-icon-box")
        .relative()
        .size(px(56.0))
        .flex_shrink_0()
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.card_bg_subtle)
        .when(cycle_ready, |d| {
            d.cursor_pointer()
                .hover(|s| s.border_color(palette.border_highlight))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.cycle_icon(cx);
                }))
        })
        .child(icon_el)
        .when(cycle_ready, |d| {
            let level_badge_tip = cycle_tooltip.clone();
            d.child(
                div()
                    .id("detail-icon-level-badge")
                    .absolute()
                    .bottom(px(-4.0))
                    .right(px(-4.0))
                    .size(px(20.0))
                    .rounded_full()
                    .bg(palette.bg_card)
                    .border_1()
                    .border_color(palette.border_default)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| {
                        s.border_color(palette.border_highlight)
                            .bg(palette.bg_hover)
                    })
                    .tooltip(move |window, cx| {
                        Tooltip::new(level_badge_tip.clone()).build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.cycle_icon(cx);
                    }))
                    .child(
                        Icon::new(if is_cycling_icon {
                            YeziIcon::LoaderCircle
                        } else {
                            YeziIcon::RefreshCw
                        })
                        .size(px(11.0))
                        .text_color(palette.text_secondary),
                    ),
            )
        });

    let badge_variant = resolve_verified_badge_variant(
        snap.is_verified,
        snap.source.as_deref(),
        snap.status.as_deref(),
    );

    let repo_url = build_app_repo_url(snap.forge_host.as_deref(), &snap.owner, &snap.repo);
    let homepage_url = resolve_external_homepage_url(snap.homepage.as_deref(), &repo_url);
    let homepage_display = homepage_url.as_deref().map(format_homepage_display);

    let move_in_state = resolve_move_in_state(&snap.summary, is_custom_existing);
    let show_move_in = move_in_state != MoveInState::Official;
    let is_moved_in = move_in_state == MoveInState::MovedIn;

    let display_category = localized_category_label(&snap.category, &snap.category_name, locale);
    let display_desc = if locale == Locale::EnUs {
        snap.description_en
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&snap.description)
            .to_string()
    } else {
        snap.description.clone()
    };

    let alt_list: Vec<String> = if !target_alternatives.is_empty() {
        target_alternatives.to_vec()
    } else {
        snap.alternatives.clone()
    };

    let star_tip: SharedString = if is_starred {
        t(locale, "detail.star_title_active").into()
    } else if is_logged_in {
        t(locale, "detail.star_title_default").into()
    } else {
        t(locale, "detail.star_title_need_auth").into()
    };

    let fav_tip: SharedString = if is_favorite {
        t(locale, "app.fav_active").into()
    } else {
        t(locale, "detail.fav_title_inactive").into()
    };

    let watch_tip: SharedString = if is_watched {
        t(locale, "detail.watch_title_active").into()
    } else {
        t(locale, "detail.watch_title_inactive").into()
    };

    let refresh_tip: SharedString = if is_refreshing {
        t(locale, "detail.refresh_title_syncing").into()
    } else {
        t(locale, "detail.refresh_title").into()
    };

    let owner_for_profile = snap.owner.clone();
    let repo_url_for_btn = repo_url.clone();
    let app_id_for_fav = snap.id.clone();
    let app_id_for_watch = snap.id.clone();
    let app_id_for_share = snap.id.clone();
    let summary_for_move = snap.summary.clone();
    let store_fav = snap.app_store.clone();
    let store_watch = snap.app_store.clone();
    let store_owner = snap.app_store.clone();
    let store_share = snap.app_store.clone();
    let store_move = snap.app_store.clone();
    let store_close = snap.app_store.clone();

    v_flex()
        .w_full()
        .px(px(20.0))
        .py(px(16.0))
        .gap(px(10.0))
        .child(
            // 顶部主行：图标 + 标题/坐标 + 右侧操作按钮组
            h_flex()
                .w_full()
                .items_start()
                .gap(px(14.0))
                .child(icon_box)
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
                                        .text_size(theme.typography.xl)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .line_height(relative(1.25))
                                        .child(snap.name.clone()),
                                )
                                .when_some(badge_variant, |row, variant| {
                                    row.child(
                                        VerifiedBadge::new(variant)
                                            .id("detail-verified-badge")
                                            .size(VerifiedBadgeSize::Md),
                                    )
                                })
                                .when(!snap.latest_version.trim().is_empty(), |row| {
                                    row.child(StatusTag::new(snap.latest_version.clone()))
                                }),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .flex_wrap()
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .child(
                                    Icon::new(forge_icon(snap.forge.as_deref()))
                                        .size(px(13.0))
                                        .text_color(palette.text_tertiary),
                                )
                                .when(!owner_for_profile.is_empty(), |row| {
                                    let owner_label = owner_for_profile.clone();
                                    let owner_tip: SharedString = t_args(
                                        locale,
                                        "detail.owner_profile_title",
                                        &[("owner", owner_for_profile.as_str())],
                                    )
                                    .into();
                                    row.child(
                                        div()
                                            .id("detail-owner-link")
                                            .px(px(4.0))
                                            .py(px(1.0))
                                            .rounded(theme.radii.xs)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(palette.bg_hover)
                                                    .text_color(palette.text_primary)
                                            })
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(owner_tip.clone()).build(window, cx)
                                            })
                                            .on_click(move |_, _, cx| {
                                                store_owner.update(cx, |s, cx| {
                                                    s.open_modal(
                                                        OpenModal::DeveloperProfile {
                                                            login: owner_for_profile.clone(),
                                                        },
                                                        cx,
                                                    );
                                                });
                                            })
                                            .child(format!("@{owner_label}")),
                                    )
                                })
                                .when(!repo_url_for_btn.is_empty(), |row| {
                                    let url = repo_url_for_btn.clone();
                                    let repo_tip: SharedString =
                                        t(locale, "detail.repo_open_title").into();
                                    row.child(
                                        div()
                                            .id("detail-repo-link")
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .px(px(4.0))
                                            .py(px(1.0))
                                            .rounded(theme.radii.xs)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(palette.bg_hover)
                                                    .text_color(palette.text_primary)
                                            })
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(repo_tip.clone()).build(window, cx)
                                            })
                                            .on_click(move |_, _, cx| {
                                                crate::utils::external::open_external_url_in_background(&url, cx);
                                            })
                                            .child(snap.id.clone())
                                            .child(
                                                Icon::new(YeziIcon::ExternalLink)
                                                    .size(px(11.0))
                                                    .text_color(palette.text_tertiary),
                                            ),
                                    )
                                }),
                        )
                        .when(!display_desc.trim().is_empty(), |col| {
                            col.child(
                                div()
                                    .text_color(palette.text_secondary)
                                    .text_size(theme.typography.sm)
                                    .line_height(relative(1.45))
                                    .child(display_desc),
                            )
                        }),
                )
                .child(
                    // 操作按钮栏
                    h_flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            Button::new("detail-action-refresh")
                                .ghost()
                                .xsmall()
                                .compact()
                                .disabled(is_refreshing)
                                .icon(
                                    Icon::new(if is_refreshing {
                                        YeziIcon::LoaderCircle
                                    } else {
                                        YeziIcon::RefreshCw
                                    })
                                    .size(px(14.0)),
                                )
                                .tooltip(refresh_tip)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.force_refresh(cx);
                                })),
                        )
                        .child(
                            Button::new("detail-action-favorite")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(
                                    Icon::new(if is_favorite {
                                        YeziIcon::StarFill
                                    } else {
                                        YeziIcon::Star
                                    })
                                    .size(px(14.0))
                                    .text_color(
                                        if is_favorite {
                                            palette.status_warning
                                        } else {
                                            palette.text_secondary
                                        },
                                    ),
                                )
                                .tooltip(fav_tip)
                                .on_click(move |_, _, cx| {
                                    store_fav.update(cx, |s, cx| {
                                        s.toggle_favorite(&app_id_for_fav, false, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("detail-action-watch")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(
                                    Icon::new(if is_watched {
                                        YeziIcon::WatchEyeActive
                                    } else {
                                        YeziIcon::Eye
                                    })
                                    .size(px(14.0))
                                    .text_color(
                                        if is_watched {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ),
                                )
                                .tooltip(watch_tip)
                                .on_click(move |_, _, cx| {
                                    store_watch.update(cx, |s, cx| {
                                        s.toggle_watch(&app_id_for_watch, cx);
                                    });
                                }),
                        )
                        .child(
                            Button::new("detail-action-github-star")
                                .ghost()
                                .xsmall()
                                .compact()
                                .disabled(is_starring || is_loading)
                                .icon(
                                    Icon::new(if is_starring {
                                        YeziIcon::LoaderCircle
                                    } else {
                                        YeziIcon::Sparkles
                                    })
                                    .size(px(14.0))
                                    .text_color(
                                        if is_starred {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ),
                                )
                                .tooltip(star_tip)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !is_logged_in {
                                        this.app_store().update(cx, |s, cx| {
                                            s.close_top_modal(cx);
                                            s.navigate_with_focus(
                                                ViewType::Settings,
                                                Some(ViewFocus::SettingsAccount),
                                                cx,
                                            );
                                            s.emit_toast(
                                                t(
                                                    Locale::current(cx),
                                                    "detail.star.login_required",
                                                ),
                                                NoticeTone::Info,
                                                cx,
                                            );
                                        });
                                        return;
                                    }
                                    this.toggle_github_star(cx);
                                })),
                        )
                        .when(show_move_in, |row| {
                            let move_tip: SharedString = if is_moved_in {
                                t(locale, "custom.moved_in_state_title").into()
                            } else {
                                t(locale, "custom.move_in_hint").into()
                            };
                            row.child(
                                Button::new("detail-action-move-in")
                                    .ghost()
                                    .xsmall()
                                    .compact()
                                    .disabled(is_moved_in || is_moving_in)
                                    .icon(
                                        Icon::new(if is_moving_in {
                                            YeziIcon::LoaderCircle
                                        } else {
                                            YeziIcon::Inbox
                                        })
                                        .size(px(14.0))
                                        .text_color(
                                            if is_moved_in {
                                                palette.brand_primary
                                            } else {
                                                palette.text_secondary
                                            },
                                        ),
                                    )
                                    .tooltip(move_tip)
                                    .on_click(move |_, _, cx| {
                                        store_move.update(cx, |s, cx| {
                                            s.move_in_to_draft(summary_for_move.clone(), cx);
                                        });
                                    }),
                            )
                        })
                        .child(
                            Button::new("detail-action-share-badge")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::Share2).size(px(14.0)))
                                .tooltip(SharedString::from(t(locale, "share_badge.entry_button")))
                                .on_click(move |_, _, cx| {
                                    store_share.update(cx, |s, cx| {
                                        s.open_modal(
                                            OpenModal::ShareBadge {
                                                app_id: app_id_for_share.clone(),
                                            },
                                            cx,
                                        );
                                    });
                                }),
                        )
                        .child(
                            Button::new("detail-action-close")
                                .ghost()
                                .xsmall()
                                .compact()
                                .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                                .tooltip(SharedString::from(t(locale, "detail.close_aria")))
                                .on_click(move |_, _, cx| {
                                    store_close.update(cx, |s, cx| {
                                        s.close_top_modal(cx);
                                    });
                                }),
                        ),
                ),
        )
        .child(
            // 元信息标签行：Star / Fork / 协议 / 分类 / 平台 / 开源平替 / 主页 / 缓存或离线标记
            h_flex()
                .w_full()
                .items_center()
                .gap(px(6.0))
                .flex_wrap()
                .child(StarTag::new(snap.stars))
                .when(snap.forks > 0, |row| {
                    let forks = snap.forks.to_string();
                    row.child(StatusTag::new(t_args(
                        locale,
                        "modal_copy.forks_count",
                        &[("count", forks.as_str())],
                    )))
                })
                .when(
                    !snap.license.trim().is_empty() && snap.license != "...",
                    |row| row.child(StatusTag::new(snap.license.clone())),
                )
                .when(!display_category.trim().is_empty(), |row| {
                    row.child(StatusTag::new(display_category))
                })
                .when(!snap.platforms.is_empty(), |row| {
                    let icons: Vec<AnyElement> = snap
                        .platforms
                        .iter()
                        .take(6)
                        .filter_map(|raw| PlatformId::parse(raw))
                        .map(|pid| {
                            Icon::new(platform_icon(pid))
                                .size(px(12.0))
                                .text_color(palette.text_tertiary)
                                .into_any_element()
                        })
                        .collect();
                    row.child(
                        h_flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(theme.radii.xs)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .bg(palette.card_bg_subtle)
                            .children(icons),
                    )
                })
                .when(!alt_list.is_empty(), |row| {
                    let targets = alt_list.join(" / ");
                    row.child(
                        StatusTag::new(t_args(
                            locale,
                            "detail.alternatives_badge",
                            &[("targets", targets.as_str())],
                        ))
                        .tone(NoticeTone::Info),
                    )
                })
                .when_some(homepage_url.zip(homepage_display), |row, (url, disp)| {
                    row.child(
                        div()
                            .id("detail-homepage-tag")
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(theme.radii.xs)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .bg(palette.card_bg_subtle)
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.xs)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .cursor_pointer()
                            .hover(|s| {
                                s.border_color(palette.border_highlight)
                                    .text_color(palette.text_primary)
                            })
                            .on_click(move |_, _, cx| {
                                crate::utils::external::open_external_url_in_background(&url, cx);
                            })
                            .child(
                                Icon::new(YeziIcon::Globe)
                                    .size(px(11.0))
                                    .text_color(palette.text_tertiary),
                            )
                            .child(disp),
                    )
                })
                .when(snap.is_stale == Some(true), |row| {
                    row.child(
                        StatusTag::new(t(locale, "detail.stale_badge")).tone(NoticeTone::Warning),
                    )
                })
                .when_some(load_error, |row, _err| {
                    row.child(
                        StatusTag::new(t(locale, "detail.sync_error")).tone(NoticeTone::Error),
                    )
                })
                .when(
                    load_error.is_none() && snap.is_stale != Some(true) && is_refreshing,
                    |row| {
                        row.child(
                            StatusTag::new(t(locale, "detail.syncing")).tone(NoticeTone::Info),
                        )
                    },
                )
                .when_some(
                    snap.cached_at
                        .filter(|_| !is_refreshing && snap.is_stale != Some(true)),
                    |row, ts| {
                        let hhmm = format_cached_time_hhmm(ts);
                        row.child(StatusTag::new(t_args(
                            locale,
                            "detail.cached_suffix",
                            &[("time", &hhmm)],
                        )))
                    },
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycle(level: i32, path: Option<&str>, remote: &str, cataloged: bool) -> IconCycleResult {
        IconCycleResult {
            path: path.map(PathBuf::from),
            remote_url: remote.to_string(),
            level,
            source: String::new(),
            is_fallback: level > 1,
            total_levels: 5,
            is_cataloged: cataloged,
        }
    }

    #[test]
    fn header_cataloged_prefers_cycle_then_explicit_then_category() {
        let c = cycle(2, None, "", true);
        assert!(resolve_header_cataloged(Some(&c), Some(false), false));
        assert!(!resolve_header_cataloged(None, Some(false), true));
        // 缺显式字段时按分类兜底，不再默认视为未收录
        assert!(resolve_header_cataloged(None, None, true));
        assert!(!resolve_header_cataloged(None, None, false));
    }

    #[test]
    fn header_icon_forces_badge_for_l5_and_empty_fallback_levels() {
        assert_eq!(
            resolve_header_icon("", Some(&cycle(5, None, "", false))),
            (None, None, true)
        );
        assert_eq!(
            resolve_header_icon("", Some(&cycle(3, None, "", false))),
            (None, None, true)
        );
        let (local, remote, force) = resolve_header_icon(
            "",
            Some(&cycle(2, None, "https://example.com/i.png", false)),
        );
        assert!(local.is_none());
        assert_eq!(remote.as_deref(), Some("https://example.com/i.png"));
        assert!(!force);
        let (_, remote, force) = resolve_header_icon("https://example.com/a.png", None);
        assert_eq!(remote.as_deref(), Some("https://example.com/a.png"));
        assert!(!force);
    }
}
