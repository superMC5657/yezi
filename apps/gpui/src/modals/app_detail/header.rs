//! `AppDetailModal` 顶栏：48×48 图标框、认证徽标、开发者跳转、仓库/最新版本/问题反馈外链、
//! 收藏/关注/Star/移入/分享徽章与强刷控制，以及星数/协议/分类/平台/体积/主页/缓存标签行。

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    format_stars, is_app_cataloged, is_plain_link_click, localized_category_label,
    resolve_move_in_state, resolve_verified_badge_variant, selectable_text, selectable_text_line,
    skeleton_box, status_icon, AppIconFrame, AppIconFrameSize, MoveInState, VerifiedBadge,
    VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::app_detail::{AppDetailModal, DetailSnapshot};
use crate::modals::modal_icon_button;
use crate::stores::{
    is_local_image_path, is_remote_http_url, OpenModal, PlatformId, ViewFocus, ViewType,
};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::{
    build_app_repo_url, format_bytes, format_cached_time_hhmm, format_homepage_display, host_os,
    platform_icon,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, transparent_black, AnyElement, Context,
    FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::{h_flex, v_flex, Icon};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::icons::IconCycleResult;
use yezi_core::models::ReleaseAsset;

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
    let curr = cycle.map(|c| c.level).unwrap_or(1);
    let total = cycle.map(|c| c.total_levels).unwrap_or(5).max(1);
    let next = if !(1..=5).contains(&curr) {
        2
    } else {
        (curr % 5) + 1
    };
    let lvl_str = next.to_string();
    let total_str = total.to_string();
    let name = icon_level_name(locale, next);
    t_args(
        locale,
        "detail.icon_next_level_title",
        &[
            ("level", &lvl_str),
            ("name", name.as_ref()),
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
/// 只有未收录应用能手动切到 L5；自动探测没有实图时保留目录快照与共享缓存。
pub(crate) fn resolve_header_icon(
    snap_icon: &str,
    icon_cycle: Option<&IconCycleResult>,
) -> (Option<PathBuf>, Option<String>, bool) {
    match icon_cycle {
        Some(c) if c.level == 5 && !c.is_cataloged => (None, None, true),
        Some(c) => {
            let local = c.path.clone().filter(|p| is_local_image_path(p));
            let remote = is_remote_http_url(&c.remote_url).then(|| c.remote_url.clone());
            if local.is_none() && remote.is_none() {
                return resolve_header_icon(snap_icon, None);
            }
            (local, remote, false)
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

fn build_issue_feedback_url(
    repo_url: &str,
    display_name: &str,
    latest_version: &str,
    locale: Locale,
) -> String {
    let title = t_args(
        locale,
        "detail.issue_feedback_title",
        &[("name", display_name), ("version", latest_version)],
    );
    let body = t_args(
        locale,
        "detail.issue_feedback_body",
        &[("version", latest_version), ("platform", host_os())],
    );
    format!(
        "{}/issues/new?title={}&body={}",
        repo_url.trim_end_matches('/'),
        urlencoding::encode(&title),
        urlencoding::encode(&body)
    )
}

/// 详情头部渲染所需的交互状态切片。
pub struct DetailHeaderState<'a> {
    pub primary_asset: Option<&'a ReleaseAsset>,
    pub icon_cycle: Option<&'a IconCycleResult>,
    pub is_cycling_icon: bool,
    pub is_starred: bool,
    pub is_starring: bool,
    pub star_unknown: bool,
    pub stars: u64,
    pub is_loading: bool,
    pub is_refreshing: bool,
    pub refresh_success_notice: bool,
    pub load_error: Option<&'a str>,
    pub target_alternatives: &'a [String],
    pub owner_focus_handle: &'a FocusHandle,
}

pub fn render_detail_header(
    snap: &DetailSnapshot,
    state: DetailHeaderState<'_>,
    cx: &mut Context<AppDetailModal>,
) -> AnyElement {
    let DetailHeaderState {
        primary_asset,
        icon_cycle,
        is_cycling_icon,
        is_starred,
        is_starring,
        star_unknown,
        stars,
        is_loading,
        is_refreshing,
        refresh_success_notice,
        load_error,
        target_alternatives,
        owner_focus_handle,
    } = state;
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let store_ref = snap.app_store.read(cx);
    let key = canonical_lookup_id(&snap.id);
    let is_favorite = store_ref.library.favorite_ids.contains(&key);
    let is_watched = store_ref.library.watched_ids.contains(&key);
    let is_logged_in = store_ref.library.oauth_user.is_some();
    let has_list_scope = store_ref
        .library
        .oauth_user
        .as_ref()
        .is_some_and(|u| u.has_list_scope);
    let is_custom_existing = store_ref.library.is_custom_or_moved_in(&snap.id);
    let is_moving_in = store_ref.library.is_moving_in(&key);
    let is_cataloged = resolve_header_cataloged(
        icon_cycle,
        snap.is_cataloged,
        is_app_cataloged(&snap.summary),
    );
    let icon_store = store_ref.icon_store();

    let (local_icon, remote_icon, force_badge) = resolve_header_icon(&snap.icon, icon_cycle);

    let mut icon_frame = AppIconFrame::new(snap.name.clone())
        .id("detail-header-icon-box")
        .app_id(snap.id.clone())
        .size(AppIconFrameSize::Lg)
        .force_badge(force_badge && icon_store.is_none());
    if let Some(store) = icon_store {
        icon_frame = icon_frame.icon_store(store);
    }
    if let Some(path) = local_icon {
        icon_frame = icon_frame.local_path(Some(path));
    }
    if let Some(url) = remote_icon {
        icon_frame = icon_frame.remote_url_hint(url);
    }

    let cycle_ready = !is_cataloged && !is_loading && !snap.owner.is_empty();
    let cycle_tooltip = next_cycle_hint(locale, icon_cycle);

    let badge_variant = resolve_verified_badge_variant(
        snap.is_verified,
        snap.source.as_deref(),
        snap.status.as_deref(),
    );

    let repo_url = build_app_repo_url(snap.forge_host.as_deref(), &snap.owner, &snap.repo);
    let homepage_url = yezi_core::models::homepage::external_homepage(
        snap.homepage.as_deref(),
        snap.forge_host.as_deref(),
        &snap.owner,
        &snap.repo,
    );
    let homepage_display = homepage_url.as_deref().map(format_homepage_display);

    let move_in_state = resolve_move_in_state(&snap.summary, is_custom_existing);
    let move_in_pending = is_loading && snap.is_cataloged.is_none();
    let show_move_in = !move_in_pending && move_in_state != MoveInState::Official;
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
        if has_list_scope {
            t(locale, "detail.star_title_default").into()
        } else {
            t(locale, "detail.star_title_no_user_scope").into()
        }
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
    let issue_url = (!repo_url.is_empty())
        .then(|| build_issue_feedback_url(&repo_url, &snap.name, &snap.latest_version, locale));
    let app_id_for_fav = snap.id.clone();
    let app_id_for_watch = snap.id.clone();
    let app_id_for_share = snap.id.clone();
    let catalog_entry = crate::modals::plugins::has_catalog_commands(cx);
    let catalog_id = snap.id.clone();
    let catalog_store = snap.app_store.clone();
    let summary_for_move = snap.summary.clone();
    let store_fav = snap.app_store.clone();
    let store_watch = snap.app_store.clone();
    let store_owner = snap.app_store.clone();
    let store_share = snap.app_store.clone();
    let store_move = snap.app_store.clone();
    let store_close = snap.app_store.clone();

    let modal_tag = || {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.0))
            .h(px(20.0))
            .px(px(8.0))
            .rounded(theme.radii.xs)
            .bg(palette.bg_fill_control)
            .text_size(theme.typography.xs)
            .font_weight(FONT_WEIGHT_MEDIUM)
            .text_color(palette.text_secondary)
            .whitespace_nowrap()
    };

    let non_github_forge = snap
        .forge
        .as_deref()
        .map(str::trim)
        .filter(|f| !f.is_empty() && !f.eq_ignore_ascii_case("github"));

    h_flex()
        .w_full()
        .px(theme.space(20.0))
        .py(theme.space(16.0))
        .gap(theme.space(16.0))
        .items_center()
        .child(icon_frame)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(4.0))
                .child(
                    // 第 1 行：应用标题 + 认证徽标 + 右侧 28×28 快捷操作组（Tauri 顺序：Refresh → Watch → Favorite → Star → MoveIn → Share → Close）
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .debug_selector(|| "detail-header-title".into())
                                        .text_color(palette.text_primary)
                                        .text_size(theme.typography.xl)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .line_height(relative(1.25))
                                        .child(selectable_text_line(
                                            "detail-header-title",
                                            &snap.name,
                                        )),
                                )
                                .when_some(badge_variant, |row, variant| {
                                    row.child(
                                        VerifiedBadge::new(variant)
                                            .id("detail-verified-badge")
                                            .size(VerifiedBadgeSize::Md),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    modal_icon_button(
                                        "detail-action-refresh",
                                        refresh_tip,
                                        if is_refreshing {
                                            YeziIcon::LoaderCircle
                                        } else {
                                            YeziIcon::RefreshCw
                                        },
                                        if is_refreshing {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                        is_refreshing,
                                        theme,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !is_refreshing {
                                                this.force_refresh(cx);
                                            }
                                        },
                                    )),
                                )
                                .child(
                                    modal_icon_button(
                                        "detail-action-watch",
                                        watch_tip,
                                        if is_watched {
                                            YeziIcon::WatchEyeActive
                                        } else {
                                            YeziIcon::Eye
                                        },
                                        if is_watched {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                        false,
                                        theme,
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            store_watch.update(cx, |s, cx| {
                                                s.toggle_watch(&app_id_for_watch, cx);
                                            });
                                        },
                                    ),
                                )
                                .child(
                                    modal_icon_button(
                                        "detail-action-favorite",
                                        fav_tip,
                                        if is_favorite {
                                            YeziIcon::BookmarkFill
                                        } else {
                                            YeziIcon::Bookmark
                                        },
                                        if is_favorite {
                                            palette.accent_star
                                        } else {
                                            palette.text_secondary
                                        },
                                        false,
                                        theme,
                                    )
                                    .on_click(
                                        move |_, _, cx| {
                                            store_fav.update(cx, |s, cx| {
                                                s.toggle_favorite(&app_id_for_fav, false, cx);
                                            });
                                        },
                                    ),
                                )
                                .child(
                                    modal_icon_button(
                                        "detail-action-github-star",
                                        star_tip,
                                        if is_starring {
                                            YeziIcon::LoaderCircle
                                        } else if is_starred {
                                            YeziIcon::StarFill
                                        } else {
                                            YeziIcon::Star
                                        },
                                        if is_starred {
                                            palette.accent_star
                                        } else {
                                            palette.text_secondary
                                        },
                                        is_starring || (is_logged_in && star_unknown),
                                        theme,
                                    )
                                    .debug_selector(|| {
                                        format!("detail-star-{is_starring}-{is_starred}-{}", stars)
                                    })
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if is_starring || (is_logged_in && star_unknown) {
                                                return;
                                            }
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
                                        },
                                    )),
                                )
                                .when(show_move_in, |row| {
                                    let move_tip: SharedString = if is_moved_in {
                                        t(locale, "custom.moved_in_state_title").into()
                                    } else {
                                        t(locale, "custom.move_in_hint").into()
                                    };
                                    row.child(
                                        modal_icon_button(
                                            "detail-action-move-in",
                                            move_tip,
                                            if is_moving_in {
                                                YeziIcon::LoaderCircle
                                            } else {
                                                YeziIcon::Inbox
                                            },
                                            if is_moved_in {
                                                palette.brand_primary
                                            } else {
                                                palette.text_secondary
                                            },
                                            is_moving_in,
                                            theme,
                                        )
                                        .when(is_moved_in, |btn| btn.cursor_default())
                                        .on_click(
                                            move |_, _, cx| {
                                                if is_moved_in || is_moving_in {
                                                    return;
                                                }
                                                store_move.update(cx, |s, cx| {
                                                    let mut summary =
                                                        summary_for_move.as_ref().clone();
                                                    summary.core.stars = stars;
                                                    s.move_in_to_draft(summary, cx);
                                                });
                                            },
                                        ),
                                    )
                                })
                                .when(catalog_entry, |row|row.child(
                                    modal_icon_button(
                                        "detail-action-plugins", t(locale,"plugins.title"), YeziIcon::Puzzle,
                                        palette.text_secondary,false,theme
                                    )
                                    .debug_selector(|| "detail-action-plugins".into())
                                    .on_click(move|_,_,cx|{
                                        catalog_store.update(cx,|s,cx|s.open_modal(
                                            OpenModal::CatalogPlugins(catalog_id.clone()),cx));
                                    })
                                ))
                                .child(
                                    modal_icon_button(
                                        "detail-action-share-badge",
                                        t(locale, "share_badge.entry_button"),
                                        YeziIcon::Share2,
                                        palette.text_secondary,
                                        false,
                                        theme,
                                    )
                                    .debug_selector(|| "detail-action-share-badge".into())
                                    .on_click(
                                        move |_, _, cx| {
                                            store_share.update(cx, |s, cx| {
                                                s.open_modal(
                                                    OpenModal::ShareBadge {
                                                        app_id: app_id_for_share.clone(),
                                                    },
                                                    cx,
                                                );
                                            });
                                        },
                                    ),
                                )
                                .child(
                                    modal_icon_button(
                                        "detail-action-close",
                                        t(locale, "detail.close_aria"),
                                        YeziIcon::X,
                                        palette.text_secondary,
                                        false,
                                        theme,
                                    )
                                    .debug_selector(|| "detail-action-close".into())
                                    .on_click(
                                        move |_, _, cx| {
                                            store_close.update(cx, |s, cx| {
                                                s.close_top_modal(cx);
                                            });
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    // 第 2 行：开发者按钮 / 仓库名 ↗ · 最新发布 vX.Y.Z · 问题反馈 + L1–L5 图标切换
                    h_flex()
                        .w_full()
                        .mb(px(2.0))
                        .items_center()
                        .gap(px(6.0))
                        .flex_wrap()
                        .text_size(theme.typography.sm)
                        .text_color(palette.text_tertiary)
                        .when(!owner_for_profile.is_empty(), |row| {
                            let login = owner_for_profile.clone();
                            let owner_focus = owner_focus_handle.clone();
                            let owner_focus_for_key = owner_focus.clone();
                            let open_owner = move |cx: &mut gpui::App| {
                                store_owner.update(cx, |s, cx| {
                                    s.open_modal(
                                        OpenModal::DeveloperProfile {
                                            login: login.clone(),
                                        },
                                        cx,
                                    );
                                });
                            };
                            let open_owner_key = open_owner.clone();
                            let owner_tip: SharedString = t_args(
                                locale,
                                "detail.owner_profile_title",
                                &[("owner", owner_for_profile.as_str())],
                            )
                            .into();
                            row.child(
                                h_flex()
                                    .id("detail-owner-link")
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .gap(px(4.0))
                                    .items_center()
                                    .rounded(theme.radii.xs)
                                    .border_1()
                                    .border_color(palette.btn_secondary_border)
                                    .bg(transparent_black())
                                    .text_color(palette.text_secondary)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_hover)
                                            .border_color(palette.border_default)
                                            .text_color(palette.text_primary)
                                    })
                                    .debug_selector(|| "detail-owner-link".into())
                                    .role(gpui::Role::Button)
                                    .aria_label(owner_tip.clone())
                                    .track_focus(&owner_focus)
                                    .focus_visible(|s| s.border_color(palette.focus_ring))
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(owner_tip.clone()).build(window, cx)
                                    })
                                    // 点击文字时 TextSelection 会把焦点落在内层 selectable_text；
                                    // 仅在内层获焦（按钮本身未直获焦）时响应 Space/Enter 激活，避免与 on_click 重复触发。
                                    .on_key_up(move |ev: &gpui::KeyUpEvent, window, cx| {
                                        if !owner_focus_for_key.is_focused(window)
                                            && !ev.keystroke.modifiers.modified()
                                            && (ev.keystroke.key == "space"
                                                || ev.keystroke.key == "enter")
                                        {
                                            cx.stop_propagation();
                                            open_owner_key(cx);
                                        }
                                    })
                                    .on_click(move |ev, _, cx| {
                                        if is_plain_link_click(ev) {
                                            open_owner(cx);
                                        }
                                    })
                                    .child(
                                        Icon::new(YeziIcon::User)
                                            .size(px(12.0))
                                            .text_color(palette.text_secondary),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(|| "detail-header-owner".into())
                                            .child(
                                                selectable_text(
                                                    "detail-header-owner",
                                                    &owner_for_profile,
                                                )
                                                .whitespace_nowrap()
                                                .cursor_pointer(),
                                            ),
                                    ),
                            )
                        })
                        .when(
                            !snap.owner.is_empty() && !repo_url_for_btn.is_empty(),
                            |row| row.child(div().text_color(palette.text_tertiary).child("/")),
                        )
                        .when(!repo_url_for_btn.is_empty(), |row| {
                            let url = repo_url_for_btn.clone();
                            let repo_tip: SharedString = t(locale, "detail.repo_open_title").into();
                            let repo_label = if snap.repo.is_empty() {
                                snap.id.clone()
                            } else {
                                snap.repo.clone()
                            };
                            row.child(
                                h_flex()
                                    .id("detail-repo-link")
                                    .card_focus(palette.focus_ring, repo_tip.clone())
                                    .debug_selector(|| "detail-repo-link".into())
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(4.0))
                                    .py(px(1.0))
                                    .rounded(theme.radii.xs)
                                    .border_1()
                                    .border_color(transparent_black())
                                    .text_color(palette.text_secondary)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_hover)
                                            .border_color(palette.border_subtle)
                                            .text_color(palette.text_primary)
                                    })
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(repo_tip.clone()).build(window, cx)
                                    })
                                    .on_click(move |ev, _, cx| {
                                        if is_plain_link_click(ev) {
                                            crate::utils::external::open_external_url_in_background(
                                                &url, cx,
                                            );
                                        }
                                    })
                                    .child(
                                        selectable_text("detail-header-repo", &repo_label)
                                            .whitespace_nowrap()
                                            .cursor_pointer(),
                                    )
                                    .child("↗"),
                            )
                        })
                        .when_some(snap.release.clone(), |mut row, record| {
                            if !record.repo.eq_ignore_ascii_case(&snap.id) {
                                row = row.child(format!("· {} {}", t(locale, "detail.install.release_repo"), record.repo));
                            }
                            if record.status == yezi_core::models::ReleaseStatus::Unavailable {
                                row = row.child(
                                    div().id("retry-release")
                                        .debug_selector(|| "detail-retry-release".into())
                                        .when(!is_refreshing, |link| link.cursor_pointer())
                                        .child(t(locale, "detail.install.retry_release"))
                                        .on_click(cx.listener(|modal, _, _, cx| {
                                            if !modal.is_refreshing { modal.force_refresh(cx); }
                                        })),
                                );
                            }
                            row
                        })
                        .when(!snap.latest_version.trim().is_empty(), |row| {
                            let version_text = t_args(
                                locale,
                                "detail.latest_release",
                                &[("version", snap.latest_version.as_str())],
                            );
                            row.child(div().text_color(palette.text_tertiary).child("·"))
                                .child(
                                    div()
                                        .debug_selector(|| "detail-header-version".into())
                                        .id("release-page")
                                        .when_some(snap.release.as_ref().and_then(|r| r.page.clone()), |link, url| {
                                            link.cursor_pointer().on_click(move |ev, _, cx| {
                                                if is_plain_link_click(ev) {
                                                    crate::utils::external::open_external_url_in_background(&url, cx);
                                                }
                                            })
                                        })
                                        .text_color(palette.text_tertiary)
                                        .child(
                                            selectable_text("detail-header-version", &version_text)
                                                .whitespace_nowrap(),
                                        ),
                                )
                        })
                        .when_some(issue_url, |row, url| {
                            let tip: SharedString = t(locale, "detail.issue_link_title").into();
                            row.child(div().text_color(palette.text_tertiary).child("·"))
                                .child(
                                    h_flex()
                                        .id("detail-issue-link")
                                        .card_focus(palette.focus_ring, tip.clone())
                                        .items_center()
                                        .gap(px(4.0))
                                        .px(px(4.0))
                                        .py(px(1.0))
                                        .rounded(theme.radii.xs)
                                        .border_1()
                                        .border_color(transparent_black())
                                        .text_color(palette.text_secondary)
                                        .font_weight(FONT_WEIGHT_MEDIUM)
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(palette.bg_hover)
                                                .border_color(palette.border_subtle)
                                                .text_color(palette.text_primary)
                                        })
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(tip.clone()).build(window, cx)
                                        })
                                        .on_click(move |_, _, cx| {
                                            crate::utils::external::open_external_url_in_background(
                                                &url, cx,
                                            );
                                        })
                                        .child(
                                            Icon::new(YeziIcon::Bug)
                                                .size(px(12.0))
                                                .text_color(palette.text_secondary),
                                        )
                                        .child(t(locale, "detail.issue_link")),
                                )
                        })
                        .when(cycle_ready, |row| {
                            let tip = cycle_tooltip.clone();
                            row.child(
                                div()
                                    .id("detail-icon-level-badge")
                                    .card_focus(palette.focus_ring, tip.clone())
                                    .tab_stop(!is_cycling_icon)
                                    .size(px(20.0))
                                    .rounded_full()
                                    .bg(palette.bg_hover)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .when(is_cycling_icon, |d| d.opacity(0.55).cursor_default())
                                    .when(!is_cycling_icon, |d| {
                                        d.cursor_pointer().hover(|s| {
                                            s.border_color(palette.border_default)
                                                .bg(palette.bg_fill_control_hover)
                                        })
                                    })
                                    .tooltip(move |window, cx| {
                                        Tooltip::new(tip.clone()).build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        if !is_cycling_icon {
                                            this.cycle_icon(cx);
                                        }
                                    }))
                                    .child(status_icon(
                                        if is_cycling_icon {
                                            YeziIcon::LoaderCircle
                                        } else {
                                            YeziIcon::RefreshCw
                                        },
                                        px(11.0),
                                        Some(palette.text_secondary),
                                    )),
                            )
                        }),
                )
                .when(!display_desc.trim().is_empty(), |col| {
                    // 第 3 行：应用简介
                    col.child(
                        div()
                            .my(px(2.0))
                            .debug_selector(|| "detail-header-desc".into())
                            .text_color(palette.text_secondary)
                            .text_size(theme.typography.base)
                            .line_height(relative(1.5))
                            .child(selectable_text("detail-header-desc", &display_desc)),
                    )
                })
                .child(
                    // 第 4 行：元信息标签行（统一 20px 高度，4px 间距）
                    h_flex()
                        .w_full()
                        .mt(px(2.0))
                        .items_center()
                        .gap(px(4.0))
                        .flex_wrap()
                        .child(
                            modal_tag()
                                .text_color(palette.text_primary)
                                .font_features(crate::components::count_badge::tabular_nums())
                                .child(
                                    Icon::new(YeziIcon::StarFill)
                                        .size(theme.space(11.0))
                                        .text_color(palette.accent_star),
                                )
                                .child(
                                    selectable_text("detail-header-stars", format_stars(stars))
                                        .whitespace_nowrap(),
                                ),
                        )
                        .when(
                            !snap.license.trim().is_empty() && snap.license != "...",
                            |row| {
                                row.child(
                                    modal_tag().child(
                                        selectable_text("detail-header-license", &snap.license)
                                            .whitespace_nowrap(),
                                    ),
                                )
                            },
                        )
                        .when(!display_category.trim().is_empty(), |row| {
                            row.child(
                                modal_tag().child(
                                    selectable_text("detail-header-category", &display_category)
                                        .whitespace_nowrap(),
                                ),
                            )
                        })
                        .child({
                            let plat_icons: Vec<AnyElement> = snap
                                .platforms
                                .iter()
                                .take(6)
                                .filter_map(|raw| PlatformId::parse(raw))
                                .map(|pid| {
                                    Icon::new(platform_icon(pid))
                                        .size(px(12.0))
                                        .text_color(palette.text_secondary)
                                        .into_any_element()
                                })
                                .collect();
                            if !plat_icons.is_empty() {
                                modal_tag()
                                    .min_w(px(52.0))
                                    .justify_center()
                                    .gap(px(4.0))
                                    .children(plat_icons)
                            } else if is_loading {
                                modal_tag()
                                    .min_w(px(52.0))
                                    .justify_center()
                                    .child(skeleton_box(px(34.0).into(), px(10.0).into(), cx))
                            } else {
                                modal_tag()
                                    .min_w(px(52.0))
                                    .justify_center()
                                    .gap(px(4.0))
                                    .child(
                                        Icon::new(YeziIcon::PlatformOther)
                                            .size(px(12.0))
                                            .text_color(palette.text_secondary),
                                    )
                                    .child(
                                        selectable_text("detail-header-platform-other", "Other")
                                            .whitespace_nowrap(),
                                    )
                            }
                        })
                        .when_some(non_github_forge, |row, forge| {
                            let label = match forge.to_ascii_lowercase().as_str() {
                                "codeberg" => t(locale, "detail.forge_codeberg").to_string(),
                                "gitea" => t(locale, "detail.forge_gitea").to_string(),
                                _ => snap
                                    .forge_host
                                    .clone()
                                    .filter(|h| !h.trim().is_empty())
                                    .unwrap_or_else(|| forge.to_string()),
                            };
                            row.child(
                                modal_tag()
                                    .bg(palette.brand_subtle)
                                    .text_color(palette.brand_primary)
                                    .border_1()
                                    .border_color(palette.border_nav_active)
                                    .child(
                                        Icon::new(forge_icon(Some(forge)))
                                            .size(px(12.0))
                                            .text_color(palette.brand_primary),
                                    )
                                    .child(
                                        selectable_text("detail-header-forge", &label)
                                            .whitespace_nowrap(),
                                    ),
                            )
                        })
                        .when_some(primary_asset, |row, asset| {
                            let size_str = format_bytes(asset.size_bytes);
                            let size_label =
                                t_args(locale, "detail.size_label", &[("size", size_str.as_str())]);
                            row.child(
                                modal_tag().child(
                                    selectable_text("detail-header-size", &size_label)
                                        .whitespace_nowrap(),
                                ),
                            )
                        })
                        .when(!alt_list.is_empty(), |row| {
                            let targets = alt_list
                                .iter()
                                .take(2)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(" · ");
                            let alt_label = t_args(
                                locale,
                                "detail.alternatives_badge",
                                &[("targets", targets.as_str())],
                            );
                            row.child(
                                modal_tag().child(
                                    selectable_text("detail-header-alternatives", &alt_label)
                                        .whitespace_nowrap(),
                                ),
                            )
                        })
                        .when_some(homepage_url.zip(homepage_display), |row, (url, disp)| {
                            row.child(
                                modal_tag()
                                    .id("detail-homepage-tag")
                                    .card_focus(palette.focus_ring, disp.clone())
                                    .debug_selector(|| "detail-homepage-tag".into())
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(palette.bg_fill_control_hover)
                                            .text_color(palette.text_primary)
                                    })
                                    .on_click(move |ev, _, cx| {
                                        if is_plain_link_click(ev) {
                                            crate::utils::external::open_external_url_in_background(
                                                &url, cx,
                                            );
                                        }
                                    })
                                    .child(
                                        Icon::new(YeziIcon::Globe)
                                            .size(px(11.0))
                                            .text_color(palette.text_secondary),
                                    )
                                    .child(
                                        div().max_w(px(200.0)).overflow_hidden().child(
                                            selectable_text_line("detail-header-homepage", &disp)
                                                .cursor_pointer(),
                                        ),
                                    ),
                            )
                        })
                        .when(snap.is_stale == Some(true), |row| {
                            let colors = NoticeTone::Warning.colors(palette);
                            row.child(
                                modal_tag()
                                    .bg(colors.background)
                                    .text_color(colors.text)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        Icon::new(YeziIcon::AlertTriangle)
                                            .size(px(11.0))
                                            .text_color(colors.icon),
                                    )
                                    .child(
                                        selectable_text(
                                            "detail-header-stale",
                                            t(locale, "detail.stale_badge"),
                                        )
                                        .whitespace_nowrap(),
                                    ),
                            )
                        })
                        .when_some(load_error, |row, _err| {
                            let colors = NoticeTone::Error.colors(palette);
                            row.child(
                                modal_tag()
                                    .bg(colors.background)
                                    .text_color(colors.text)
                                    .child(
                                        Icon::new(YeziIcon::AlertTriangle)
                                            .size(px(11.0))
                                            .text_color(colors.icon),
                                    )
                                    .child(
                                        selectable_text(
                                            "detail-header-sync-error",
                                            t(locale, "detail.sync_error"),
                                        )
                                        .whitespace_nowrap(),
                                    ),
                            )
                        })
                        .when(
                            load_error.is_none() && snap.is_stale != Some(true) && is_refreshing,
                            |row| {
                                let colors = NoticeTone::Info.colors(palette);
                                row.child(
                                    modal_tag()
                                        .bg(colors.background)
                                        .text_color(colors.text)
                                        .child(status_icon(
                                            YeziIcon::LoaderCircle,
                                            px(11.0),
                                            Some(colors.icon),
                                        ))
                                        .child(
                                            selectable_text(
                                                "detail-header-syncing",
                                                t(locale, "detail.syncing"),
                                            )
                                            .whitespace_nowrap(),
                                        ),
                                )
                            },
                        )
                        .when(
                            load_error.is_none()
                                && snap.is_stale != Some(true)
                                && !is_refreshing
                                && refresh_success_notice,
                            |row| {
                                let colors = NoticeTone::Success.colors(palette);
                                row.child(
                                    modal_tag()
                                        .bg(colors.background)
                                        .text_color(colors.text)
                                        .child(
                                            Icon::new(YeziIcon::CheckCircle2)
                                                .size(px(11.0))
                                                .text_color(colors.icon),
                                        )
                                        .child(
                                            selectable_text(
                                                "detail-header-sync-success",
                                                t(locale, "detail.sync_success"),
                                            )
                                            .whitespace_nowrap(),
                                        ),
                                )
                            },
                        )
                        .when_some(
                            snap.cached_at.filter(|_| {
                                !is_refreshing
                                    && !refresh_success_notice
                                    && snap.is_stale != Some(true)
                            }),
                            |row, ts| {
                                let hhmm = format_cached_time_hhmm(ts);
                                let cached_label =
                                    t_args(locale, "detail.cached_suffix", &[("time", &hhmm)]);
                                row.child(
                                    modal_tag()
                                        .text_color(palette.text_secondary)
                                        .opacity(0.8)
                                        .child(
                                            Icon::new(YeziIcon::Clock)
                                                .size(px(11.0))
                                                .text_color(palette.text_secondary),
                                        )
                                        .child(
                                            selectable_text(
                                                "detail-header-cached-at",
                                                &cached_label,
                                            )
                                            .whitespace_nowrap(),
                                        ),
                                )
                            },
                        ),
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
        // 缺显式字段时按分类兜底判定收录态
        assert!(resolve_header_cataloged(None, None, true));
        assert!(!resolve_header_cataloged(None, None, false));
    }

    #[test]
    fn header_icon_only_forces_badge_for_uncataloged_l5() {
        assert_eq!(
            resolve_header_icon("", Some(&cycle(5, None, "", false))),
            (None, None, true)
        );
        assert_eq!(
            resolve_header_icon("", Some(&cycle(3, None, "", false))),
            (None, None, false)
        );
        assert_eq!(
            resolve_header_icon("cached.png", Some(&cycle(5, None, "", true))),
            (Some("cached.png".into()), None, false)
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

    #[test]
    fn issue_feedback_url_encodes_title_and_body() {
        let url =
            build_issue_feedback_url("https://github.com/acme/pi/", "pi", "v1.8.0", Locale::ZhCn);
        assert!(url.starts_with("https://github.com/acme/pi/issues/new?title="));
        assert!(url.contains("&body="));
        assert!(url.contains("v1.8.0"));
    }
}
