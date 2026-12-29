//! 广场作品卡片组件（`LaunchpadCard`）：展示图标、认证标签、置顶徽章、作者头像、作者自荐语、7 日涨星与社区互动按钮。

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, relative, AnyElement, App, Div, ElementId, Entity, MouseButton,
    SharedString, Stateful,
};
use gpui_component::tooltip::Tooltip;
use gpui_component::Icon;
use yezi_core::launchpad::LaunchpadEntry;

use crate::assets::YeziIcon;
use crate::components::app_card::CardFocus as _;
use crate::components::{
    card_description, format_stars, localized_category_label, resolve_move_in_state, AppIconFrame,
    AppIconFrameSize, CachedAvatar, InstallActionButton, InstallStatus, MoveInState, StatusTag,
    VerifiedBadge, VerifiedBadgeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::app_store::AppStore;
use crate::stores::navigation::OpenModal;
use crate::stores::selectors::row_alias_keys;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};

use super::sort::{days_since_launch, normalize_id};

pub type LaunchpadCardCallback = Rc<dyn Fn(&str, &mut App)>;

/// 广场卡片交互回调集合（由 [`super::LaunchpadView`] 注入，绑定会话乐观变更逻辑）。
pub struct LaunchpadCardHandlers {
    pub on_toggle_upvote: LaunchpadCardCallback,
    pub on_toggle_star: LaunchpadCardCallback,
    /// 点击卡片：打开项目弹窗，没有讨论时打开应用详情。
    pub on_open: LaunchpadCardCallback,
    pub on_open_discussion: LaunchpadCardCallback,
    pub preview_disabled: bool,
}

/// 广场卡片渲染入参。
pub struct LaunchpadCardProps<'a> {
    pub entry: &'a LaunchpadEntry,
    pub section: &'a str,
    pub focused: bool,
    pub star_busy: bool,
    pub upvote_busy: bool,
    pub now_ms: f64,
    pub locale: Locale,
}
/// 根据当前语言解析作者自荐语（英文界面优先显示 `maker_note_en`）。
pub fn resolve_maker_note(entry: &LaunchpadEntry, locale: Locale) -> String {
    if matches!(locale, Locale::EnUs) {
        if let Some(en) = entry
            .maker_note_en
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return en.to_string();
        }
    }
    entry.maker_note.trim().to_string()
}

// 自荐语和摘要有时仅大小写、空白、尾部标点不同，或其中一个是另一个的摘录。
fn show_description(description: &str, note: &str) -> bool {
    fn normalize(text: &str) -> String {
        text.split_whitespace()
            .collect::<String>()
            .trim_end_matches(['.', '。', '…', '!', '！'])
            .to_lowercase()
    }
    let description = normalize(description);
    let note = normalize(note);
    !description.is_empty()
        && (note.is_empty() || !(note.contains(&description) || description.contains(&note)))
}

pub(crate) fn format_launched_label(launched_at: &str, now_ms: f64, locale: Locale) -> String {
    match days_since_launch(launched_at, now_ms) {
        Some(0) => t(locale, "launchpad.launched_today").to_string(),
        Some(days) => {
            let count = days.to_string();
            t_args(locale, "launchpad.launched_days_ago", &[("count", &count)])
        }
        None => String::new(),
    }
}

fn build_source_url(entry: &LaunchpadEntry) -> String {
    if let Some((coord, _)) = yezi_core::launchpad::parse_preflight_coord(&entry.summary.core.id) {
        if coord.forge == yezi_core::forge::ForgeType::GitLab {
            return coord.project_url();
        }
    }
    let host = entry
        .summary
        .core
        .forge_host
        .as_deref()
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or("github.com");
    if !entry.summary.core.owner.is_empty() && !entry.summary.core.repo.is_empty() {
        return format!(
            "https://{host}/{}/{}",
            entry.summary.core.owner, entry.summary.core.repo
        );
    }
    format!("https://{host}/{}", entry.summary.core.id)
}

/// 作者主页：GitHub 作者在应用内打开，其他平台的作者打开清单给出的主页。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MakerHome {
    Profile(String),
    External(String),
}

impl MakerHome {
    pub(crate) fn of(entry: &LaunchpadEntry) -> Self {
        if is_github(entry) {
            Self::Profile(maker_login(entry))
        } else {
            Self::External(entry.maker.html_url.clone())
        }
    }

    pub(crate) fn open(&self, store: &Entity<AppStore>, cx: &mut App) {
        match self {
            Self::Profile(login) => {
                let login = login.clone();
                store.update(cx, |s, cx| {
                    s.open_modal(OpenModal::DeveloperProfile { login }, cx);
                });
            }
            Self::External(url) if !url.trim().is_empty() => {
                crate::utils::external::open_external_url(url, cx);
            }
            Self::External(_) => {}
        }
    }
}

pub(crate) fn maker_login(entry: &LaunchpadEntry) -> String {
    let login = entry.maker.login.trim();
    if login.is_empty() {
        entry.summary.core.owner.clone()
    } else {
        login.to_owned()
    }
}

fn is_github(entry: &LaunchpadEntry) -> bool {
    let forge = entry.summary.core.forge.as_deref().map(str::trim);
    forge.is_none_or(|f| f.is_empty() || f.eq_ignore_ascii_case("github"))
}

/// 卡片底部的互动按钮：平时没有底色，悬停时填充。`busy` 时不响应也不进焦点序列。
fn card_action(
    id: String,
    tip: SharedString,
    busy: bool,
    preview: bool,
    theme: &YeziTheme,
) -> Stateful<Div> {
    let palette = &theme.palette;
    let (hover_bg, hover_text) = (palette.bg_fill_control, palette.text_primary);
    div()
        .debug_selector({
            let id = id.clone();
            move || id
        })
        .id(ElementId::Name(id.into()))
        .when(!preview, |d| {
            d.card_focus(palette.focus_ring, tip.clone())
                .tab_stop(!busy)
        })
        .h(theme.space(28.0))
        .min_w(theme.space(28.0))
        .px(px(7.0))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .rounded(theme.radii.sm)
        .text_size(theme.typography.sm)
        .font_weight(FONT_WEIGHT_MEDIUM)
        .font_features(crate::components::count_badge::tabular_nums())
        .text_color(palette.text_secondary)
        .when(busy, |d| d.opacity(0.6).cursor_default())
        .when(!busy, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(hover_text))
        })
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// 作品和预览都按清单 URL 取图，避免继承其他页面按仓库选择的图标。
fn launchpad_icon_frame(entry: &LaunchpadEntry) -> AppIconFrame {
    let core = &entry.summary.core;
    AppIconFrame::new(core.name.clone())
        .size(AppIconFrameSize::Md)
        .icon_bg(core.icon_bg.clone())
        .icon_source(&core.icon)
}

/// 渲染单张广场作品卡片。
pub fn render_launchpad_card(
    props: LaunchpadCardProps<'_>,
    app_store: &Entity<AppStore>,
    handlers: &LaunchpadCardHandlers,
    cx: &App,
) -> AnyElement {
    crate::frame_trace::count("28.launchpad.card");
    let LaunchpadCardProps {
        entry,
        section,
        focused,
        star_busy,
        upvote_busy,
        now_ms,
        locale,
    } = props;
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let store = app_store.read(cx);

    let lower_id = normalize_id(&entry.summary.core.id);
    let is_custom_existing = store.library.has_custom_id(&lower_id);
    let is_moving_in = store.library.is_moving_in(&lower_id);
    let move_in_state = resolve_move_in_state(&entry.summary, is_custom_existing);

    let aliases = row_alias_keys(
        &entry.summary.core.id,
        Some(&entry.summary.core.owner),
        Some(&entry.summary.core.repo),
        entry.summary.core.forge.as_deref(),
    );
    let is_installed = aliases
        .iter()
        .any(|key| store.library.installed_by_key(key).is_some());
    let is_local_collected = aliases
        .iter()
        .any(|key| store.library.is_local_library_key(key));
    let is_managed = store.library.installed_loaded.then_some(is_installed);
    let is_installing = aliases
        .iter()
        .any(|key| store.library.installing_app_ids.contains(key));

    let maker_note = resolve_maker_note(entry, locale);
    let launched_label = format_launched_label(&entry.launched_at, now_ms, locale);
    let maker_login = maker_login(entry);
    let maker_home = MakerHome::of(entry);
    let maker_tooltip: SharedString = t_args(
        locale,
        "launchpad.maker_profile",
        &[("login", &maker_login)],
    )
    .into();

    let card_id = format!("lp-card-{section}-{lower_id}");
    let summary = entry.summary.clone();
    let summary_id_detail_btn = entry.summary.core.id.clone();
    let summary_id_install = entry.summary.core.id.clone();
    let summary_id_launch = entry.summary.core.id.clone();
    let summary_id_upvote = entry.summary.core.id.clone();
    let summary_id_star = entry.summary.core.id.clone();
    let summary_id_disc = entry.summary.core.id.clone();
    let summary_id_badge = entry.summary.core.id.clone();

    let source_url = build_source_url(entry);

    let store_detail_btn = app_store.clone();
    let store_maker = app_store.clone();
    let open_card = handlers.on_open.clone();
    let open_discussion = handlers.on_open_discussion.clone();
    let store_badge = app_store.clone();
    let store_move = app_store.clone();
    let store_install = app_store.clone();
    let store_launch = app_store.clone();
    let on_upvote = handlers.on_toggle_upvote.clone();
    let on_star = handlers.on_toggle_star.clone();
    let preview_disabled = handlers.preview_disabled;

    let is_github = is_github(entry);
    let badge = VerifiedBadge::from_app(
        entry.summary.core.is_verified,
        if is_local_collected {
            Some("local")
        } else {
            entry.summary.core.source.as_deref()
        },
        entry.summary.core.status.as_deref(),
    )
    .map(|b| b.size(VerifiedBadgeSize::Sm));
    let category_label = localized_category_label(
        &entry.summary.core.category,
        &entry.summary.core.category_name,
        locale,
    );
    let raw_desc = card_description(&entry.summary, locale, "");
    let show_desc = show_description(&raw_desc, &maker_note);
    let note_tooltip = maker_note.clone();
    let version_label = {
        let v = entry.summary.core.latest_version.trim();
        (!v.is_empty() && !v.eq_ignore_ascii_case("latest")).then(|| v.to_string())
    };
    let delta_7d_label = (entry.stars_7d_delta > 0).then(|| {
        let count = format_stars(entry.stars_7d_delta.max(0) as u64);
        t_args(locale, "launchpad.stars_week", &[("count", &count)])
    });
    let platform_icons: Vec<YeziIcon> = if entry.summary.core.platforms.is_empty() {
        vec![YeziIcon::PlatformOther]
    } else {
        let platforms = entry.summary.core.platforms.iter();
        platforms.map(|p| YeziIcon::for_platform(p)).collect()
    };
    let forge_tag = (!is_github).then(|| {
        let forge = entry.summary.core.forge.as_deref().unwrap_or("github");
        let host = entry
            .summary
            .core
            .forge_host
            .as_deref()
            .filter(|h| !h.trim().is_empty())
            .unwrap_or(forge);
        (forge.to_string(), host.to_string())
    });

    let summary_id_card = entry.summary.core.id.clone();
    let upvote_tip: SharedString = t(
        locale,
        if entry.viewer_has_upvoted {
            "launchpad.upvoted"
        } else {
            "launchpad.upvote"
        },
    )
    .into();
    let disc_tip: SharedString = t(locale, "launchpad.discussion").into();
    let star_tip: SharedString = t(
        locale,
        if entry.viewer_has_starred {
            "launchpad.unstar"
        } else {
            "launchpad.star"
        },
    )
    .into();
    let move_tip: SharedString = t(locale, "custom.move_in_hint").into();
    let share_tip: SharedString = t(locale, "share_badge.title").into();
    let source_tip: SharedString = t(locale, "launchpad.open_source").into();

    div()
        .debug_selector(|| card_id.clone())
        .id(ElementId::Name(card_id.into()))
        .when(!preview_disabled, |d| {
            d.card_focus(palette.focus_ring, entry.summary.core.name.clone())
        })
        .w_full()
        .h_full()
        .p(px(16.0))
        .rounded(theme.radii.xl)
        .when(focused, |d| {
            d.border_2().border_color(palette.border_nav_active)
        })
        .when(!focused, |d| {
            d.border_1().border_color(palette.border_subtle)
        })
        .bg(palette.bg_card)
        .hover(|s| {
            s.bg(palette.bg_card_hover)
                .border_color(palette.border_highlight)
        })
        .flex()
        .flex_col()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            if !preview_disabled {
                open_card(&summary_id_card, cx);
            }
        })
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(launchpad_icon_frame(entry))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .min_w_0()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(theme.typography.base)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(entry.summary.core.name.clone()),
                                )
                                .when_some(badge, |this, b| this.child(b))
                                .when(entry.is_pinned, |this| {
                                    this.child(StatusTag::new(t(locale, "launchpad.spotlight_tag")))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .min_w_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("lp-maker-{section}-{lower_id}").into(),
                                        ))
                                        .when(!preview_disabled, |d| {
                                            d.card_focus(palette.focus_ring, maker_tooltip.clone())
                                        })
                                        .rounded(theme.radii.xs)
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .min_w_0()
                                        .max_w_full()
                                        .overflow_hidden()
                                        .cursor_pointer()
                                        .text_color(palette.text_secondary)
                                        .hover(|s| s.text_color(palette.text_primary).underline())
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(maker_tooltip.clone()).build(window, cx)
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            if !preview_disabled {
                                                maker_home.open(&store_maker, cx);
                                            }
                                        })
                                        .child(
                                            CachedAvatar::new(maker_login.clone(), px(18.0))
                                                .maybe_src_url(Some(&entry.maker.avatar_url))
                                                .app_id(entry.summary.core.id.clone()),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme.typography.xs)
                                                .child(format!("@{maker_login}")),
                                        ),
                                )
                                .when(!launched_label.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .child(format!("· {launched_label}")),
                                    )
                                })
                                .when(!category_label.trim().is_empty(), |this| {
                                    this.child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .child(format!("· {category_label}")),
                                    )
                                }),
                        ),
                ),
        )
        .when(!maker_note.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .text_size(theme.typography.sm)
                    .line_height(relative(1.45))
                    .line_clamp(2)
                    .text_ellipsis()
                    .overflow_hidden()
                    .text_color(palette.text_primary)
                    .id(SharedString::from(format!("lp-note-{section}-{lower_id}")))
                    .tooltip(move |window, cx| Tooltip::new(note_tooltip.clone()).build(window, cx))
                    .child(maker_note),
            )
        })
        .when(show_desc, |this| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(theme.typography.xs)
                    .text_color(palette.text_tertiary)
                    .child(raw_desc),
            )
        })
        .child(
            div()
                .w_full()
                .mt_auto()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    // 平台、版本与涨星是弱一级的说明文字，不用标签底色
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .flex_wrap()
                        .text_size(theme.typography.xs)
                        .line_height(relative(1.4))
                        .text_color(palette.text_tertiary)
                        .font_features(crate::components::count_badge::tabular_nums())
                        .child(div().flex().items_center().gap(px(4.0)).children(
                            platform_icons.into_iter().map(|icon| {
                                Icon::new(icon)
                                    .size(px(11.0))
                                    .text_color(palette.text_tertiary)
                            }),
                        ))
                        .children(version_label)
                        .children(delta_7d_label)
                        .when_some(forge_tag, |this, (forge, host)| {
                            this.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        Icon::new(YeziIcon::for_forge(&forge))
                                            .size(px(12.0))
                                            .text_color(palette.text_tertiary),
                                    )
                                    .child(host),
                            )
                        }),
                )
                .child(
                    // 不设宽度：负边距让行左移，右缘仍贴住卡片内边距
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(2.0))
                        // 无底色按钮的图标与上方文字左对齐
                        .ml(px(-7.0))
                        .child(
                            card_action(
                                format!("lp-upvote-{section}-{lower_id}"),
                                upvote_tip,
                                upvote_busy,
                                preview_disabled,
                                theme,
                            )
                            .when(entry.viewer_has_upvoted, |d| {
                                d.text_color(palette.brand_primary)
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                if !(preview_disabled || upvote_busy) {
                                    on_upvote(&summary_id_upvote, cx);
                                }
                            })
                            .child(
                                Icon::new(YeziIcon::upvote(entry.viewer_has_upvoted))
                                    .size(px(13.0)),
                            )
                            .child(entry.discussion_upvotes.to_string()),
                        )
                        .child(
                            card_action(
                                format!("lp-disc-{section}-{lower_id}"),
                                disc_tip,
                                false,
                                preview_disabled,
                                theme,
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                if !preview_disabled {
                                    open_discussion(&summary_id_disc, cx);
                                }
                            })
                            .child(Icon::new(YeziIcon::MessageSquare).size(px(13.0)))
                            .child(
                                entry
                                    .discussion_comments_count
                                    .map_or_else(|| "–".to_string(), |n| n.to_string()),
                            ),
                        )
                        .when(is_github, |this| {
                            this.child(
                                card_action(
                                    format!("lp-star-{section}-{lower_id}"),
                                    star_tip,
                                    star_busy,
                                    preview_disabled,
                                    theme,
                                )
                                .when(entry.viewer_has_starred, |d| {
                                    d.text_color(palette.text_primary)
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if !(preview_disabled || star_busy) {
                                        on_star(&summary_id_star, cx);
                                    }
                                })
                                .child(
                                    Icon::new(if entry.viewer_has_starred {
                                        YeziIcon::StarFill
                                    } else {
                                        YeziIcon::Star
                                    })
                                    .size(px(13.0))
                                    .when(entry.viewer_has_starred, |ic| {
                                        ic.text_color(palette.accent_star)
                                    }),
                                )
                                .child(format_stars(entry.summary.core.stars)),
                            )
                        })
                        .when(!is_github, |this| {
                            this.when(entry.summary.core.stars > 0, |d| {
                                d.child(
                                    div()
                                        .px(px(7.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_size(theme.typography.sm)
                                        .text_color(palette.text_tertiary)
                                        .child(Icon::new(YeziIcon::Star).size(px(13.0)))
                                        .child(format_stars(entry.summary.core.stars)),
                                )
                            })
                            .child(
                                card_action(
                                    format!("lp-source-{section}-{lower_id}"),
                                    source_tip,
                                    false,
                                    preview_disabled,
                                    theme,
                                )
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if !preview_disabled {
                                        crate::utils::external::open_external_url(&source_url, cx);
                                    }
                                })
                                .child(Icon::new(YeziIcon::ExternalLink).size(px(13.0))),
                            )
                        })
                        .when(move_in_state == MoveInState::Available, |this| {
                            this.child(
                                card_action(
                                    format!("lp-move-{section}-{lower_id}"),
                                    move_tip,
                                    is_moving_in,
                                    preview_disabled,
                                    theme,
                                )
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if preview_disabled || is_moving_in {
                                        return;
                                    }
                                    let app = summary.clone();
                                    store_move.update(cx, |s, cx| {
                                        s.move_in_to_draft(app, cx);
                                    });
                                })
                                .child(Icon::new(YeziIcon::Inbox).size(px(13.0))),
                            )
                        })
                        .child(
                            card_action(
                                format!("lp-badge-{section}-{lower_id}"),
                                share_tip,
                                false,
                                preview_disabled,
                                theme,
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                if preview_disabled {
                                    return;
                                }
                                let id = summary_id_badge.clone();
                                store_badge.update(cx, |s, cx| {
                                    s.open_modal(OpenModal::ShareBadge { app_id: id }, cx);
                                });
                            })
                            .child(Icon::new(YeziIcon::Share2).size(px(13.0))),
                        )
                        .child(
                            div()
                                .debug_selector(|| format!("lp-primary-{section}-{lower_id}"))
                                .ml_auto()
                                .flex_shrink_0()
                                .child(
                                    InstallActionButton::new(
                                        ElementId::Name(
                                            format!("lp-install-{section}-{lower_id}").into(),
                                        ),
                                        entry.summary.core.id.clone(),
                                        entry.summary.core.name.clone(),
                                        entry.summary.core.platforms.clone(),
                                        InstallStatus::new(is_installed, is_managed, is_installing),
                                    )
                                    .tab_stop(!preview_disabled)
                                    .on_open_detail(move |_, _, cx| {
                                        if preview_disabled {
                                            return;
                                        }
                                        let id = summary_id_detail_btn.clone();
                                        store_detail_btn.update(cx, |s, cx| {
                                            s.open_modal(
                                                OpenModal::AppDetail {
                                                    app_id: id,
                                                    force_refresh: false,
                                                },
                                                cx,
                                            );
                                        });
                                    })
                                    .on_quick_install(move |_, _, cx| {
                                        if preview_disabled {
                                            return;
                                        }
                                        let id = summary_id_install.clone();
                                        store_install.update(cx, |s, cx| {
                                            s.quick_install(&id, cx);
                                        });
                                    })
                                    .on_launch(
                                        move |_, _, cx| {
                                            if preview_disabled {
                                                return;
                                            }
                                            let id = summary_id_launch.clone();
                                            store_launch.update(cx, |s, cx| {
                                                s.launch_app(&id, cx);
                                            });
                                        },
                                    ),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use crate::stores::icon_store::AdmitIconHitArgs;
    use crate::utils::launchpad_submit::{build_preview_launchpad_entry, LaunchpadSubmitForm};
    use gpui::{Context, Render, TestAppContext, VisualTestContext, Window};
    use gpui_component::Root;
    use std::path::Path;

    #[test]
    fn gitlab_card_links_preserve_the_private_instance_and_subgroups() {
        let id = "gitlab:office./team/sub/tool";
        let entry = crate::views::launchpad::tests::make_entry(id, false, &["linux"]);
        let url = build_source_url(&entry);
        assert_eq!(url, "https://office./team/sub/tool");
        assert_eq!(
            yezi_core::launchpad::parse_preflight_coord(&url).unwrap().1,
            id
        );
    }

    #[test]
    fn description_does_not_repeat_the_maker_quote() {
        assert!(!show_description("  Git UI… ", "git UI!"));
        assert!(!show_description("工具。", "新一代工具！"));
        assert!(!show_description("New Git UI", "Git UI"));
        assert!(show_description("More details", "Git UI"));
        assert!(show_description("More details", ""));
        assert!(!show_description("", "Git UI"));
    }

    #[gpui::test]
    fn plaza_grid_keeps_large_counts_and_actions_inside_each_card(cx: &mut TestAppContext) {
        use crate::components::CardGrid;
        use crate::views::launchpad::tests::make_entry;
        use gpui::size;
        use yezi_core::config::CardSize;

        struct Grid(
            Entity<AppStore>,
            Rc<std::cell::Cell<usize>>,
            Rc<std::cell::RefCell<Vec<String>>>,
        );
        impl Render for Grid {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let cards = (0..6)
                    .map(|i| {
                        let mut entry =
                            make_entry(&format!("org/tool{i}"), true, &["linux", "windows"]);
                        entry.maker.login = "long-author".repeat(6);
                        entry.maker_note_en = Some("A note worth opening. ".repeat(5));
                        entry.summary.core.description = "A distinct description".into();
                        entry.summary.core.stars = 1_234_567;
                        entry.discussion_comments_count = Some(12_345);
                        entry.discussion_upvotes = 34_567;
                        if i >= 2 {
                            entry.discussion_number = 0;
                            entry.discussion_repo.clear();
                            if i == 3 {
                                entry.discussion_url = "https://example.com/forum".into();
                            } else if i == 5 {
                                entry.discussion_url = "no link".into();
                            }
                        }
                        let votes = self.1.clone();
                        let discussions = self.2.clone();
                        render_launchpad_card(
                            LaunchpadCardProps {
                                entry: &entry,
                                section: "grid",
                                focused: false,
                                star_busy: false,
                                upvote_busy: i == 0,
                                now_ms: 0.,
                                locale: Locale::EnUs,
                            },
                            &self.0,
                            &LaunchpadCardHandlers {
                                on_toggle_upvote: Rc::new(move |_, _| votes.set(votes.get() + 1)),
                                on_toggle_star: Rc::new(|_, _| {}),
                                on_open: Rc::new(|_, _| panic!("vote bubbled to card")),
                                on_open_discussion: Rc::new(move |id, _| {
                                    discussions.borrow_mut().push(id.to_owned());
                                }),
                                preview_disabled: false,
                            },
                            cx,
                        )
                    })
                    .collect();
                CardGrid::new("test-plaza-grid", cards, CardSize::Wide)
            }
        }

        let votes = Rc::new(std::cell::Cell::new(0));
        let discussions = Rc::new(std::cell::RefCell::new(Vec::new()));
        let (store, handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = AppStore::init(cx);
                let grid = cx.new(|_| Grid(store.clone(), votes.clone(), discussions.clone()));

                (store, Root::new(grid, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        for scale in [
            crate::theme::UiScale::Scale100,
            crate::theme::UiScale::Scale150,
        ] {
            store.update(&mut vcx, |s, _| {
                s.library.oauth_user = (scale == crate::theme::UiScale::Scale150).then(|| {
                    yezi_core::oauth::OAuthUser {
                        login: "alice".into(),
                        avatar_url: String::new(),
                        has_list_scope: false,
                        has_org_scope: true,
                        is_expired: false,
                    }
                });
            });
            vcx.update(|w, cx| crate::theme::set_ui_scale(scale, Some(w), cx));
            // 刚好放得下两张：每张都是最窄的样子
            vcx.simulate_resize(size(px(800. * scale.factor()), px(1300.)));
            for _ in 0..2 {
                vcx.run_until_parked();
                vcx.update(|w, cx| w.draw(cx).clear(cx));
            }
            let card = vcx.debug_bounds("lp-card-grid-org/tool0").unwrap();
            let second = vcx.debug_bounds("lp-card-grid-org/tool1").unwrap();
            let third = vcx.debug_bounds("lp-card-grid-org/tool2").unwrap();
            assert_eq!(second.top(), card.top());
            assert!(second.left() > card.right());
            assert!(third.top() > card.bottom());
            for id in [
                "lp-upvote-grid-org/tool2",
                "lp-disc-grid-org/tool2",
                "lp-upvote-grid-org/tool3",
                "lp-disc-grid-org/tool3",
                "lp-upvote-grid-org/tool4",
                "lp-disc-grid-org/tool4",
                "lp-upvote-grid-org/tool5",
                "lp-disc-grid-org/tool5",
            ] {
                assert!(vcx.debug_bounds(id).is_some(), "{id}");
            }
            for id in [
                "lp-upvote-grid-org/tool0",
                "lp-disc-grid-org/tool0",
                "lp-star-grid-org/tool0",
                "lp-primary-grid-org/tool0",
            ] {
                let action = vcx.debug_bounds(id).unwrap();
                assert!(
                    action.left() >= card.left()
                        && action.right() <= card.right()
                        && action.bottom() <= card.bottom()
                        && action.size.height > px(0.),
                    "{id}: {action:?} outside {card:?}"
                );
            }
            let before = votes.get();
            let busy = vcx
                .debug_bounds("lp-upvote-grid-org/tool0")
                .unwrap()
                .center();
            let ready = vcx
                .debug_bounds("lp-upvote-grid-org/tool1")
                .unwrap()
                .center();
            vcx.simulate_click(busy, gpui::Modifiers::none());
            assert_eq!(votes.get(), before, "pending vote was sent twice");
            vcx.simulate_click(ready, gpui::Modifiers::none());
            assert_eq!(
                votes.get(),
                before + 1,
                "unrelated card must stay interactive"
            );
            assert!(discussions.borrow().is_empty());
            for id in [
                "lp-disc-grid-org/tool0",
                "lp-disc-grid-org/tool1",
                "lp-disc-grid-org/tool3",
            ] {
                let button = vcx.debug_bounds(id).unwrap();
                vcx.simulate_click(button.center(), gpui::Modifiers::none());
            }
            assert_eq!(discussions.take(), ["org/tool0", "org/tool1", "org/tool3"]);
        }
    }

    #[gpui::test]
    fn launchpad_submit_preview_icon_uses_its_url_without_changing_real_card(
        cx: &mut TestAppContext,
    ) {
        const ID: &str = "maker/open-app";
        const B_URL: &str = "https://example.invalid/preflight-b.png";
        struct Card {
            entry: LaunchpadEntry,
            store: Entity<AppStore>,
            preview: bool,
        }
        impl Render for Card {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                render_launchpad_card(
                    LaunchpadCardProps {
                        entry: &self.entry,
                        section: if self.preview {
                            "wizard-preview"
                        } else {
                            "pinned"
                        },
                        focused: false,
                        star_busy: false,
                        upvote_busy: false,
                        now_ms: 0.0,
                        locale: Locale::EnUs,
                    },
                    &self.store,
                    &LaunchpadCardHandlers {
                        on_toggle_upvote: Rc::new(|_, _| {}),
                        on_toggle_star: Rc::new(|_, _| {}),
                        on_open: Rc::new(|_, _| {}),
                        on_open_discussion: Rc::new(|_, _| {}),
                        preview_disabled: self.preview,
                    },
                    cx,
                )
            }
        }

        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/brand/icons");
        let path_a = assets.join("32x32.png");
        let path_b = assets.join("128x128.png");
        let ((icons, card), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::EnUs);
                crate::theme::init(cx);
                let store = AppStore::init(cx);
                let icons = store.read(cx).icon_store().unwrap();
                icons.update(cx, |icons, cx| {
                    assert!(
                        icons
                            .admit_icon_hit(AdmitIconHitArgs::local(ID, path_a.clone()), cx)
                            .accepted
                    );
                    let mut b = AdmitIconHitArgs::local("fixture/seed-b", path_b.clone());
                    b.remote_url = Some(B_URL.into());
                    assert!(icons.admit_icon_hit(b, cx).accepted);
                });
                let card = cx.new(|_| Card {
                    entry: build_preview_launchpad_entry(
                        &LaunchpadSubmitForm {
                            app_name: "Demo".into(),
                            maker_note: "Example".into(),
                            ..Default::default()
                        },
                        None,
                        None,
                    ),
                    store,
                    preview: false,
                });

                ((icons, card.clone()), Root::new(card, window, cx))
            });
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        for pinned in [false, true] {
            if pinned {
                icons.update(&mut vcx, |icons, cx| {
                    icons.admit_icon_hit(AdmitIconHitArgs::explicit_badge(ID).force(true), cx);
                });
            }
            for (preview, source, expected) in [
                (false, "", "app-icon-fallback-"),
                (false, B_URL, "app-icon-image-"),
                (
                    true,
                    "https://example.invalid/unavailable.png",
                    "app-icon-fallback-",
                ),
                (true, B_URL, "app-icon-image-"),
                (true, "", "app-icon-fallback-"),
                (false, "", "app-icon-fallback-"),
            ] {
                card.update(&mut vcx, |card, cx| {
                    card.preview = preview;
                    card.entry.summary.core.icon = source.into();
                    cx.notify();
                });
                for _ in 0..5 {
                    vcx.update(|window, cx| {
                        window.refresh();
                        window.draw(cx).clear(cx);
                    });
                    vcx.run_until_parked();
                }
                assert!(
                    vcx.debug_bounds(expected).is_some(),
                    "preview={preview}; pinned={pinned}; source={source}; missing {expected}"
                );
                icons.read_with(&vcx, |icons, _| {
                    assert_eq!(icons.is_explicit_badge(ID), pinned);
                    assert_eq!(icons.resolved_path(ID), (!pinned).then_some(&path_a));
                    assert_eq!(icons.cached_path_for_url(B_URL), Some(&path_b));
                });
            }
        }
    }
}
