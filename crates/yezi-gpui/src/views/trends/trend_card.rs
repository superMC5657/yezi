//! 趋势榜单行渲染组件：名次角标、涨星标签、目录卡复用与未收录仓库降级行。

use std::collections::HashSet;

use gpui::{div, prelude::*, px, AnyElement, App, ElementId, Entity, FontWeight, SharedString};
use gpui_component::Icon;
use yezi_core::models::{AppCore, AppSummary};
use yezi_core::trends::models::TrendBoardId;

use crate::app_runtime::YeziGlobal;
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, AppCard, AppCardVariant, AppIconFrame, AppIconFrameSize, StarTag, StatusTag,
    VerifiedBadge, VerifiedBadgeSize, VerifiedBadgeVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::app_store::AppStore;
use crate::stores::selectors::has_id_alias_match;
use crate::theme::{YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};

use super::trend_session::{normalize_id, DisplayTrendItem};

/// 根据榜单返回涨星文案（当且仅当 `stars_gained` 为 `Some(n)` 且 `n > 0` 时调用）。
pub fn format_stars_gained(
    locale: Locale,
    board: TrendBoardId,
    stars_gained: Option<u64>,
) -> Option<String> {
    let n = stars_gained.filter(|&v| v > 0)?;
    let key = match board {
        TrendBoardId::Daily => "trends.stars_gained_today",
        TrendBoardId::Monthly => "trends.stars_gained_month",
        TrendBoardId::Weekly | TrendBoardId::New | TrendBoardId::Rising | TrendBoardId::Healthy => {
            "trends.stars_gained_week"
        }
    };
    let count_str = n.to_string();
    Some(t_args(locale, key, &[("count", &count_str)]))
}

fn open_external_url(url: &str, cx: &App) {
    if let Some(global) = YeziGlobal::try_global(cx) {
        let _ = global.core.system().open_url(url);
    }
}

fn bare_trend_to_summary(entry: &DisplayTrendItem) -> AppSummary {
    AppSummary {
        core: AppCore {
            id: entry.item.id.clone(),
            name: entry.item.name.clone(),
            description_en: None,
            owner: entry.item.owner.clone(),
            repo: entry.item.repo.clone(),
            icon: String::new(),
            icon_bg: String::new(),
            description: entry.item.description.clone().unwrap_or_default(),
            stars: entry.item.stars,
            forks: entry.item.forks.unwrap_or(0),
            license: String::new(),
            latest_version: String::new(),
            category: String::new(),
            category_name: String::new(),
            is_verified: false,
            forge: Some("github".to_string()),
            forge_host: Some("github.com".to_string()),
            homepage: entry.item.url.clone(),
            platforms: Vec::new(),
            is_cataloged: Some(false),
            source: None,
            status: None,
            added_at: None,
            alternatives: Vec::new(),
        },
    }
}

fn render_rank_pill(rank: usize, cx: &App) -> AnyElement {
    let palette = &YeziTheme::global(cx).palette;
    let is_top3 = rank <= 3;
    div()
        .min_w(px(34.0))
        .h(px(28.0))
        .px(px(8.0))
        .rounded(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .bg(if is_top3 {
            palette.brand_subtle
        } else {
            palette.bg_fill_control
        })
        .border_color(if is_top3 {
            palette.brand_primary
        } else {
            palette.border_subtle
        })
        .text_size(px(12.0))
        .font_weight(if is_top3 {
            FontWeight::BOLD
        } else {
            FONT_WEIGHT_SEMIBOLD
        })
        .text_color(if is_top3 {
            palette.brand_primary
        } else {
            palette.text_tertiary
        })
        .child(format!("#{rank}"))
        .into_any_element()
}

/// 渲染单条趋势行：命中目录或充实摘要时复用 [`AppCard`] 并附加名次与涨星标签；未充实降级为骨架/裸行。
pub fn render_trend_row(
    entry: &DisplayTrendItem,
    board: TrendBoardId,
    locale: Locale,
    app_store: &Entity<AppStore>,
    cx: &App,
) -> AnyElement {
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;
    let gained_label = format_stars_gained(locale, board, entry.item.stars_gained);

    let rank_col = div()
        .w(px(76.0))
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.0))
        .pt(px(4.0))
        .child(render_rank_pill(entry.rank, cx))
        .when_some(gained_label, |this, label| {
            this.child(
                div()
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(999.0))
                    .bg(palette.status_success_bg)
                    .text_size(px(10.5))
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .text_color(palette.status_success)
                    .child(label),
            )
        });

    if let Some(summary) = entry.best_summary() {
        let card_id: SharedString = format!("trend-card-{}-{}", entry.rank, entry.lower_id).into();
        let repo_url = entry
            .item
            .url
            .clone()
            .unwrap_or_else(|| format!("https://github.com/{}", entry.item.id));
        let card = AppCard::new(ElementId::Name(card_id), summary.clone())
            .variant(AppCardVariant::FeaturedCard)
            .bind_app_store(app_store.clone(), cx);

        return div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.0))
            .child(rank_col)
            .child(div().flex_1().min_w_0().child(card))
            .child(
                div().pt(px(10.0)).flex_shrink_0().child(
                    div()
                        .id(ElementId::Name(
                            format!("trend-open-url-{}-{}", entry.rank, entry.lower_id).into(),
                        ))
                        .w(px(30.0))
                        .h(px(30.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_color(palette.border_subtle)
                        .bg(palette.bg_fill_control)
                        .hover(|s| s.bg(palette.bg_fill_control_hover))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_click(move |_, _, cx| {
                            open_external_url(&repo_url, cx);
                        })
                        .child(
                            Icon::new(YeziIcon::ExternalLink)
                                .size(px(14.0))
                                .text_color(palette.text_tertiary),
                        ),
                ),
            )
            .into_any_element();
    }

    let store_state = app_store.read(cx);
    let custom_ids = store_state.library.custom_ids();
    let local_collected_ids: HashSet<String> = store_state
        .catalog
        .local_library_summaries
        .iter()
        .map(|a| normalize_id(&a.core.id))
        .collect();
    let is_local = has_id_alias_match(
        &entry.item.id,
        Some(&entry.item.owner),
        Some(&entry.item.repo),
        Some("github"),
        &local_collected_ids,
    );
    let watched_set: HashSet<String> = store_state.library.watched_ids.iter().cloned().collect();
    let is_watched = has_id_alias_match(
        &entry.item.id,
        Some(&entry.item.owner),
        Some(&entry.item.repo),
        Some("github"),
        &watched_set,
    );
    let is_custom = custom_ids.contains(&entry.lower_id);
    let is_moving_in = store_state.library.moved_in_ids.contains(&entry.lower_id);

    let owner_label = t_args(locale, "trends.built_by", &[("owner", &entry.item.owner)]);
    let desc_text = entry
        .item
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(|| t(locale, "trends.no_desc").to_string());

    let repo_id_watch = entry.item.id.clone();
    let bare_summary = bare_trend_to_summary(entry);
    let repo_url = entry
        .item
        .url
        .clone()
        .unwrap_or_else(|| format!("https://github.com/{}", entry.item.id));
    let store_for_watch = app_store.clone();
    let store_for_move = app_store.clone();

    div()
        .w_full()
        .flex()
        .items_start()
        .gap(px(12.0))
        .child(rank_col)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .p(px(14.0))
                .rounded(theme.radii.lg)
                .border_1()
                .border_color(palette.border_subtle)
                .bg(palette.bg_card)
                .flex()
                .items_start()
                .gap(px(12.0))
                .child(
                    AppIconFrame::new(entry.item.name.clone())
                        .app_id(entry.item.id.clone())
                        .size(AppIconFrameSize::Md),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .flex_wrap()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                                        .text_color(palette.text_primary)
                                        .child(entry.item.name.clone()),
                                )
                                .when(is_local, |this| {
                                    this.child(
                                        VerifiedBadge::new(VerifiedBadgeVariant::Local)
                                            .size(VerifiedBadgeSize::Sm),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(palette.text_tertiary)
                                        .child(owner_label),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(palette.text_secondary)
                                .line_clamp(2)
                                .child(desc_text),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .pt(px(2.0))
                                .child(StarTag::new(entry.item.stars))
                                .when(entry.enrichment_loading, |this| {
                                    this.child(skeleton_box(px(64.0).into(), px(18.0).into(), cx))
                                }),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .flex_shrink_0()
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("trend-bare-watch-{}", entry.lower_id).into(),
                                ))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(if is_watched {
                                    palette.brand_primary
                                } else {
                                    palette.border_subtle
                                })
                                .bg(if is_watched {
                                    palette.brand_subtle
                                } else {
                                    palette.bg_fill_control
                                })
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(12.0))
                                .text_color(if is_watched {
                                    palette.brand_primary
                                } else {
                                    palette.text_secondary
                                })
                                .on_click(move |_, _, cx| {
                                    let id = repo_id_watch.clone();
                                    store_for_watch.update(cx, |s, cx| {
                                        s.toggle_watch(&id, cx);
                                    });
                                })
                                .child(
                                    Icon::new(if is_watched {
                                        YeziIcon::WatchEyeActive
                                    } else {
                                        YeziIcon::Eye
                                    })
                                    .size(px(13.0))
                                    .text_color(
                                        if is_watched {
                                            palette.brand_primary
                                        } else {
                                            palette.text_secondary
                                        },
                                    ),
                                )
                                .child(t(
                                    locale,
                                    if is_watched {
                                        "app_card.watch_active"
                                    } else {
                                        "app_card.watch_inactive"
                                    },
                                )),
                        )
                        .when(!is_custom, |this| {
                            let move_label = if is_moving_in {
                                t(locale, "custom.moving_in")
                            } else {
                                t(locale, "custom.move_in")
                            };
                            let app_for_move = bare_summary.clone();
                            this.child(
                                div()
                                    .id(ElementId::Name(
                                        format!("trend-bare-move-{}", entry.lower_id).into(),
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
                                    .text_size(px(12.0))
                                    .text_color(palette.text_secondary)
                                    .on_click(move |_, _, cx| {
                                        let app = app_for_move.clone();
                                        store_for_move.update(cx, |s, cx| {
                                            s.move_in_to_draft(app, cx);
                                        });
                                    })
                                    .child(
                                        Icon::new(YeziIcon::Plus)
                                            .size(px(13.0))
                                            .text_color(palette.text_secondary),
                                    )
                                    .child(move_label),
                            )
                        })
                        .when(is_custom, |this| {
                            this.child(StatusTag::new(t(locale, "custom.moved_in_state")))
                        })
                        .child(
                            div()
                                .id(ElementId::Name(
                                    format!("trend-bare-open-{}", entry.lower_id).into(),
                                ))
                                .w(px(28.0))
                                .h(px(28.0))
                                .rounded(px(8.0))
                                .border_1()
                                .border_color(palette.border_subtle)
                                .bg(palette.bg_fill_control)
                                .hover(|s| s.bg(palette.bg_fill_control_hover))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_click(move |_, _, cx| {
                                    open_external_url(&repo_url, cx);
                                })
                                .child(
                                    Icon::new(YeziIcon::ExternalLink)
                                        .size(px(13.0))
                                        .text_color(palette.text_tertiary),
                                ),
                        ),
                ),
        )
        .into_any_element()
}
