//! 广场作品卡片组件（`LaunchpadCard`）：展示图标、认证标签、置顶徽章、作者头像、单行自荐语、7 日涨星与社区互动按钮。

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, ElementId, Entity, SharedString};
use gpui_component::tooltip::Tooltip;
use gpui_component::Icon;
use yezi_core::launchpad::LaunchpadEntry;

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    resolve_move_in_state, AppIconFrame, AppIconFrameSize, CachedAvatar, InstallActionButton,
    InstallStatus, MoveInState, StarTag, StatusTag, VerifiedBadge, VerifiedBadgeSize,
    VerifiedBadgeVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::app_store::AppStore;
use crate::stores::navigation::OpenModal;
use crate::stores::platform_filter::format_platform_labels;
use crate::stores::selectors::has_id_alias_match;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};

use super::sort::{days_since_launch, normalize_id};

pub type LaunchpadCardCallback = Rc<dyn Fn(&str, &mut App)>;

/// 广场卡片交互回调集合（由 [`super::LaunchpadView`] 注入，绑定会话乐观变更逻辑）。
pub struct LaunchpadCardHandlers {
    pub on_toggle_upvote: LaunchpadCardCallback,
    pub on_toggle_star: LaunchpadCardCallback,
    pub preview_disabled: bool,
}

/// 广场卡片渲染入参。
pub struct LaunchpadCardProps<'a> {
    pub entry: &'a LaunchpadEntry,
    pub section: &'a str,
    pub focused: bool,
    pub now_ms: f64,
    pub locale: Locale,
}

fn open_url(url: &str, cx: &App) {
    if let Some(global) = YeziGlobal::try_global(cx) {
        let _ = global.core.system().open_url(url);
    }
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

fn format_launched_label(launched_at: &str, now_ms: f64, locale: Locale) -> String {
    match days_since_launch(launched_at, now_ms) {
        Some(0) => t(locale, "launchpad.launched_today").to_string(),
        Some(days) => {
            let count = days.to_string();
            t_args(locale, "launchpad.launched_days_ago", &[("count", &count)])
        }
        None => launched_at.chars().take(10).collect(),
    }
}

fn build_source_url(entry: &LaunchpadEntry) -> String {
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

/// 作品图标：透传 `core.icon`（远端 URL 作为补图提示，已落盘本地路径直接展示）与 `icon_bg`。
fn launchpad_icon_frame(entry: &LaunchpadEntry) -> AppIconFrame {
    let core = &entry.summary.core;
    let mut frame = AppIconFrame::new(core.name.clone())
        .app_id(core.id.clone())
        .size(AppIconFrameSize::Md)
        .icon_bg(core.icon_bg.clone());
    let icon = core.icon.trim();
    if !icon.is_empty() {
        frame = if icon.starts_with("http://") || icon.starts_with("https://") {
            frame.remote_url_hint(icon.to_string())
        } else {
            frame.local_path(Some(PathBuf::from(icon)))
        };
    }
    frame
}

/// 渲染单张广场作品卡片。
pub fn render_launchpad_card(
    props: LaunchpadCardProps<'_>,
    app_store: &Entity<AppStore>,
    handlers: &LaunchpadCardHandlers,
    cx: &App,
) -> AnyElement {
    let LaunchpadCardProps {
        entry,
        section,
        focused,
        now_ms,
        locale,
    } = props;
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let store = app_store.read(cx);

    let lower_id = normalize_id(&entry.summary.core.id);
    let custom_ids = store.library.custom_ids();
    let is_custom_existing = custom_ids.contains(&lower_id);
    let is_moving_in = store.library.moved_in_ids.contains(&lower_id);
    let move_in_state = resolve_move_in_state(&entry.summary, is_custom_existing);

    let installed_set = store.library.installed_id_set();
    let is_installed = has_id_alias_match(
        &entry.summary.core.id,
        Some(&entry.summary.core.owner),
        Some(&entry.summary.core.repo),
        entry.summary.core.forge.as_deref(),
        &installed_set,
    );
    let local_collected_ids: HashSet<String> = store
        .catalog
        .local_library_summaries
        .iter()
        .map(|a| normalize_id(&a.core.id))
        .collect();
    let is_local_collected = has_id_alias_match(
        &entry.summary.core.id,
        Some(&entry.summary.core.owner),
        Some(&entry.summary.core.repo),
        entry.summary.core.forge.as_deref(),
        &local_collected_ids,
    );
    let managed_ids = store.library.visible_managed_id_set();
    let is_managed = managed_ids.as_ref().map(|set| {
        has_id_alias_match(
            &entry.summary.core.id,
            Some(&entry.summary.core.owner),
            Some(&entry.summary.core.repo),
            entry.summary.core.forge.as_deref(),
            set,
        )
    });
    let installing_set: HashSet<String> = store
        .library
        .installing_app_ids
        .iter()
        .map(|s| normalize_id(s))
        .collect();
    let is_installing = has_id_alias_match(
        &entry.summary.core.id,
        Some(&entry.summary.core.owner),
        Some(&entry.summary.core.repo),
        entry.summary.core.forge.as_deref(),
        &installing_set,
    );

    let maker_note = resolve_maker_note(entry, locale);
    let launched_label = format_launched_label(&entry.launched_at, now_ms, locale);
    let maker_login = entry.maker.login.clone();
    let maker_tooltip: SharedString = t_args(
        locale,
        "launchpad.maker_profile",
        &[("login", &maker_login)],
    )
    .into();

    let card_id = format!("lp-card-{section}-{lower_id}");
    let summary = entry.summary.clone();
    let summary_id_detail = entry.summary.core.id.clone();
    let summary_id_detail_btn = entry.summary.core.id.clone();
    let summary_id_install = entry.summary.core.id.clone();
    let summary_id_launch = entry.summary.core.id.clone();
    let summary_id_upvote = entry.summary.core.id.clone();
    let summary_id_star = entry.summary.core.id.clone();
    let summary_id_disc = entry.summary.core.id.clone();
    let summary_id_badge = entry.summary.core.id.clone();

    let disc_repo = entry.discussion_repo.clone();
    let disc_number = entry.discussion_number;
    let source_url = build_source_url(entry);

    let store_detail = app_store.clone();
    let store_detail_btn = app_store.clone();
    let store_maker = app_store.clone();
    let store_disc = app_store.clone();
    let store_badge = app_store.clone();
    let store_move = app_store.clone();
    let store_install = app_store.clone();
    let store_launch = app_store.clone();
    let on_upvote = handlers.on_toggle_upvote.clone();
    let on_star = handlers.on_toggle_star.clone();
    let preview_disabled = handlers.preview_disabled;

    let platforms_label = format_platform_labels(&entry.summary.core.platforms);
    let version_label = (!entry.summary.core.latest_version.trim().is_empty())
        .then(|| entry.summary.core.latest_version.trim().to_string());
    let delta_7d_label = (entry.stars_7d_delta > 0).then(|| {
        let count = entry.stars_7d_delta.to_string();
        t_args(locale, "launchpad.stars_week", &[("count", &count)])
    });

    div()
        .id(ElementId::Name(card_id.into()))
        .w_full()
        .p(px(16.0))
        .rounded(theme.radii.lg)
        .border_1()
        .border_color(if focused {
            palette.brand_primary
        } else {
            palette.border_subtle
        })
        .bg(if focused {
            palette.brand_subtle
        } else {
            palette.bg_card
        })
        .hover(|s| s.border_color(palette.border_default))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(move |_, _, cx| {
            if preview_disabled {
                return;
            }
            let id = summary_id_detail.clone();
            store_detail.update(cx, |s, cx| {
                s.open_modal(
                    OpenModal::AppDetail {
                        app_id: id,
                        force_refresh: false,
                    },
                    cx,
                );
            });
        })
        .child(
            div()
                .w_full()
                .flex()
                .items_start()
                .gap(px(12.0))
                .child(launchpad_icon_frame(entry))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .text_size(theme.typography.md)
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(entry.summary.core.name.clone()),
                                )
                                .when(entry.summary.core.is_verified, |this| {
                                    this.child(
                                        VerifiedBadge::new(VerifiedBadgeVariant::Verified)
                                            .size(VerifiedBadgeSize::Sm),
                                    )
                                })
                                .when(is_local_collected, |this| {
                                    this.child(
                                        VerifiedBadge::new(VerifiedBadgeVariant::Local)
                                            .size(VerifiedBadgeSize::Sm),
                                    )
                                })
                                .when(entry.is_pinned, |this| {
                                    this.child(StatusTag::new(t(locale, "launchpad.spotlight_tag")))
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .id(ElementId::Name(
                                            format!("lp-maker-{section}-{lower_id}").into(),
                                        ))
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(999.0))
                                        .bg(palette.bg_fill_control)
                                        .hover(|s| s.bg(palette.bg_fill_control_hover))
                                        .cursor_pointer()
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(maker_tooltip.clone()).build(window, cx)
                                        })
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            if preview_disabled {
                                                return;
                                            }
                                            let login = maker_login.clone();
                                            store_maker.update(cx, |s, cx| {
                                                s.open_modal(
                                                    OpenModal::DeveloperProfile { login },
                                                    cx,
                                                );
                                            });
                                        })
                                        .child(
                                            CachedAvatar::new(entry.maker.login.clone(), px(16.0))
                                                .maybe_src_url(Some(&entry.maker.avatar_url))
                                                .app_id(entry.summary.core.id.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(theme.typography.xs)
                                                .text_color(palette.text_secondary)
                                                .child(format!("@{}", entry.maker.login)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(theme.typography.xs)
                                        .text_color(palette.text_tertiary)
                                        .child(launched_label),
                                ),
                        ),
                ),
        )
        .when(!maker_note.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .pl(px(10.0))
                    .py(px(3.0))
                    .border_l_2()
                    .border_color(palette.border_default)
                    .text_size(theme.typography.sm)
                    .text_color(palette.text_secondary)
                    .child(maker_note),
            )
        })
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .flex_wrap()
                .when(!platforms_label.is_empty(), |this| {
                    this.child(StatusTag::new(platforms_label))
                })
                .when_some(version_label, |this, ver| this.child(StatusTag::new(ver)))
                .when_some(delta_7d_label, |this, delta| {
                    this.child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(999.0))
                            .bg(palette.status_success_bg)
                            .text_size(theme.typography.xs)
                            .font_weight(FONT_WEIGHT_MEDIUM)
                            .text_color(palette.status_success)
                            .child(delta),
                    )
                })
                .child(StarTag::new(entry.summary.core.stars)),
        )
        .child(
            div()
                .w_full()
                .pt(px(4.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .flex_wrap()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_wrap()
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("lp-upvote-{section}-{lower_id}").into(),
                                ))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if entry.viewer_has_upvoted {
                                    palette.brand_primary
                                } else {
                                    palette.border_subtle
                                })
                                .bg(if entry.viewer_has_upvoted {
                                    palette.brand_subtle
                                } else {
                                    palette.bg_fill_control
                                })
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(theme.typography.sm)
                                .font_weight(FONT_WEIGHT_MEDIUM)
                                .text_color(if entry.viewer_has_upvoted {
                                    palette.brand_primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if preview_disabled {
                                        return;
                                    }
                                    on_upvote(&summary_id_upvote, cx);
                                })
                                .child(Icon::new(YeziIcon::ArrowBigUp).size(px(14.0)).text_color(
                                    if entry.viewer_has_upvoted {
                                        palette.brand_primary
                                    } else {
                                        palette.text_secondary
                                    },
                                ))
                                .child(format!(
                                    "{} {}",
                                    if entry.viewer_has_upvoted {
                                        t(locale, "launchpad.upvoted")
                                    } else {
                                        t(locale, "launchpad.upvote")
                                    },
                                    entry.discussion_upvotes
                                )),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("lp-disc-{section}-{lower_id}").into(),
                                ))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.bg_fill_control)
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(theme.typography.sm)
                                .text_color(palette.text_secondary)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if preview_disabled {
                                        return;
                                    }
                                    store_disc.update(cx, |s, cx| {
                                        s.open_modal(
                                            OpenModal::LaunchpadDiscussion {
                                                discussion_repo: disc_repo.clone(),
                                                discussion_number: disc_number,
                                                app_id: Some(summary_id_disc.clone()),
                                            },
                                            cx,
                                        );
                                    });
                                })
                                .child(
                                    Icon::new(YeziIcon::MessageSquare)
                                        .size(px(13.0))
                                        .text_color(palette.text_secondary),
                                )
                                .child(format!(
                                    "{} {}",
                                    t(locale, "launchpad.discussion"),
                                    entry.discussion_comments_count
                                )),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("lp-star-{section}-{lower_id}").into(),
                                ))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if entry.viewer_has_starred {
                                    palette.brand_primary
                                } else {
                                    palette.border_subtle
                                })
                                .bg(if entry.viewer_has_starred {
                                    palette.brand_subtle
                                } else {
                                    palette.bg_fill_control
                                })
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(theme.typography.sm)
                                .text_color(if entry.viewer_has_starred {
                                    palette.brand_primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if preview_disabled {
                                        return;
                                    }
                                    on_star(&summary_id_star, cx);
                                })
                                .child(
                                    Icon::new(if entry.viewer_has_starred {
                                        YeziIcon::StarFill
                                    } else {
                                        YeziIcon::Star
                                    })
                                    .size(px(13.0))
                                    .text_color(
                                        if entry.viewer_has_starred {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ),
                                )
                                .child(t(
                                    locale,
                                    if entry.viewer_has_starred {
                                        "launchpad.unstar"
                                    } else {
                                        "launchpad.star"
                                    },
                                )),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .when(move_in_state == MoveInState::Available, |this| {
                            let label = if is_moving_in {
                                t(locale, "custom.moving_in")
                            } else {
                                t(locale, "custom.move_in")
                            };
                            let app_for_move = summary.clone();
                            this.child(
                                div()
                                    .id(ElementId::Name(
                                        format!("lp-move-{section}-{lower_id}").into(),
                                    ))
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .bg(palette.bg_fill_control)
                                    .hover(|s| s.bg(palette.bg_fill_control_hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_secondary)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        if preview_disabled {
                                            return;
                                        }
                                        let app = app_for_move.clone();
                                        store_move.update(cx, |s, cx| {
                                            s.move_in_to_draft(app, cx);
                                        });
                                    })
                                    .child(
                                        Icon::new(YeziIcon::Inbox)
                                            .size(px(12.0))
                                            .text_color(palette.text_tertiary),
                                    )
                                    .child(label),
                            )
                        })
                        .when(move_in_state == MoveInState::MovedIn, |this| {
                            this.child(StatusTag::new(t(locale, "custom.moved_in_state")))
                        })
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("lp-badge-{section}-{lower_id}").into(),
                                ))
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.bg_fill_control)
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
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
                                .child(
                                    Icon::new(YeziIcon::Share2)
                                        .size(px(12.5))
                                        .text_color(palette.text_tertiary),
                                ),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("lp-source-{section}-{lower_id}").into(),
                                ))
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.bg_fill_control)
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    if preview_disabled {
                                        return;
                                    }
                                    open_url(&source_url, cx);
                                })
                                .child(
                                    Icon::new(YeziIcon::ExternalLink)
                                        .size(px(12.5))
                                        .text_color(palette.text_tertiary),
                                ),
                        )
                        .child(
                            InstallActionButton::new(
                                ElementId::Name(format!("lp-install-{section}-{lower_id}").into()),
                                entry.summary.core.id.clone(),
                                entry.summary.core.name.clone(),
                                entry.summary.core.platforms.clone(),
                                InstallStatus::new(is_installed, is_managed, is_installing),
                            )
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
                            .on_launch(move |_, _, cx| {
                                if preview_disabled {
                                    return;
                                }
                                let id = summary_id_launch.clone();
                                store_launch.update(cx, |s, cx| {
                                    s.launch_app(&id, cx);
                                });
                            }),
                        ),
                ),
        )
        .into_any_element()
}
