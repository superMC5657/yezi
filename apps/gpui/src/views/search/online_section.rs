//! 搜索结果页在线 GitHub 搜索分区渲染（触发按钮、限流提示、分页列表与加载更多）。

use super::{trigger_online_search, PageIntent};
use crate::assets::YeziIcon;
use crate::components::{
    skeleton_box, AppCard, AppCardVariant, CountBadge, FilterEmptyState, StatusBanner,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppStore, OnlineSearchErrorKind, ViewFocus, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use crate::views::ViewShell;
use gpui::{
    div, prelude::FluentBuilder as _, px, relative, AnyElement, App, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use yezi_core::models::AppSummary;

pub struct OnlineSectionProps<'a> {
    pub app_store: &'a Entity<AppStore>,
    pub online_filtered_apps: std::rc::Rc<Vec<AppSummary>>,
    pub view: gpui::WeakEntity<super::SearchResultsView>,
    pub raw_online_count: usize,
    pub is_searching_local: bool,
    pub is_searching_online: bool,
    pub online_search_performed: bool,
    pub online_has_more: bool,
    pub is_loading_online_more: bool,
    pub online_error: Option<OnlineSearchErrorKind>,
}

/// 在线结果数已落定（已检索、未在加载/本地检索中且无错误）时才展示 `CountBadge`；
fn online_count_ready(props: &OnlineSectionProps<'_>) -> bool {
    !props.is_searching_local
        && props.online_error.is_none()
        && props.online_search_performed
        && !props.is_searching_online
        && !props.is_loading_online_more
}

pub fn render_online_section(props: OnlineSectionProps<'_>, cx: &App) -> AnyElement {
    let locale = Locale::current(cx);
    let theme = YeziTheme::global(cx);
    let palette = &theme.palette;

    let visible_count = props.online_filtered_apps.len();
    let count_ready = online_count_ready(&props);
    let store_trigger = props.app_store.clone();
    let store_reset = props.app_store.clone();
    let store_login = props.app_store.clone();

    let search = &props.app_store.read(cx).search;
    let page = search.online_page;
    let seq = search.search_seq;
    let more_error = search.online_more_error;
    let retry_view = props.view.clone();
    let pull_view = props.view.clone();
    let can_pull = visible_count > 0
        && props.online_has_more
        && more_error.is_none()
        && !props.is_searching_online
        && !props.is_loading_online_more;
    let error_banner = more_error.or(props.online_error).map(|kind| {
        let (selector, retry_key, error_key) = if more_error.is_some() {
            ("online-more-retry", "latest.retry", "latest.list_error")
        } else {
            (
                "online-retry",
                "search.retry_online",
                "search.online_failed",
            )
        };
        let (tone, msg_key) = match kind {
            OnlineSearchErrorKind::RateLimited => (NoticeTone::Warning, "search.rate_limited"),
            OnlineSearchErrorKind::Network | OnlineSearchErrorKind::Unavailable => {
                (NoticeTone::Error, error_key)
            }
        };
        let mut banner =
            StatusBanner::new(tone, t(locale, msg_key).to_string()).icon(YeziIcon::AlertTriangle);
        if kind == OnlineSearchErrorKind::RateLimited {
            banner = banner.action(
                Button::new("search-rate-limit-login")
                    .primary()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::LogIn).size(px(12.0)))
                    .label(t(locale, "search.login_to_boost").to_string())
                    .on_click(move |_, _, cx| {
                        store_login.update(cx, |s, cx| {
                            s.navigate_with_focus(
                                ViewType::Settings,
                                Some(ViewFocus::SettingsAccount),
                                cx,
                            );
                        });
                    }),
            );
        }
        let store_r = props.app_store.clone();
        banner.action(
            Button::new("search-online-error-retry")
                .debug_selector(move || selector.into())
                .secondary()
                .xsmall()
                .compact()
                .label(t(locale, retry_key).to_string())
                .on_click(move |_, _, cx| {
                    if more_error.is_some() {
                        let _ = retry_view.update(cx, |this, cx| {
                            this.request_more(seq, page, PageIntent::Retry, cx)
                        });
                    } else if store_r.read(cx).search.search_seq == seq
                        && !store_r.read(cx).search.is_loading_online_more
                    {
                        trigger_online_search(&store_r, true, cx);
                    }
                }),
        )
    });

    let (header_error, footer_error) = if more_error.is_some() {
        (None, error_banner)
    } else {
        (error_banner, None)
    };
    let view = props.view;
    let apps = props.online_filtered_apps;
    let store = props.app_store.clone();
    let keys = apps.clone();
    let cards =
        crate::components::AppRowList::new("search-online", visible_count, move |ix, _, cx| {
            let app = &apps[ix];
            let store_move = store.clone();
            AppCard::new(
                SharedString::from(format!(
                    "search-online-{}",
                    yezi_core::forge::canonical_lookup_id(&app.core.id)
                )),
                app.clone(),
            )
            .variant(AppCardVariant::CompactRow)
            .bind_app_store(store.clone(), cx)
            .on_move_in(move |summary, _, cx| {
                store_move.update(cx, |s, cx| s.move_in_to_draft(summary.clone(), cx));
            })
        })
        .row_key(move |ix| yezi_core::forge::canonical_lookup_id(&keys[ix].core.id))
        .sizing_behavior(gpui::ListSizingBehavior::Infer);

    let empty_or_trigger = (visible_count == 0).then(|| {
        if props.raw_online_count > 0 && !props.is_searching_online {
            return FilterEmptyState::new(
                "search-online-filter-reset",
                t(locale, "featured.empty_title").to_string(),
                t(locale, "featured.reset_device_filter").to_string(),
                move |_, _, cx| {
                    store_reset.update(cx, |s, cx| s.reset_platform_filter(cx));
                },
            )
            .icon(YeziIcon::Globe)
            .description(t(locale, "featured.empty_desc").to_string())
            .into_any_element();
        }

        let prompt_text = if props.is_searching_online {
            t(locale, "search.online_searching").to_string()
        } else if props.is_searching_local {
            t(locale, "search.local_searching").to_string()
        } else if props.online_search_performed {
            t(locale, "search.online_empty").to_string()
        } else {
            t(locale, "search.online_prompt").to_string()
        };

        let btn_label = if props.online_search_performed {
            t(locale, "search.retry_online").to_string()
        } else {
            t(locale, "search.search_online_btn").to_string()
        };
        let force_ref = props.online_search_performed;
        let show_trigger = !props.is_searching_local && !props.is_searching_online;

        v_flex()
            .id("search-online-empty")
            .w_full()
            .items_center()
            .justify_center()
            .pt(px(8.0))
            .pb(px(28.0))
            .gap(px(8.0))
            .child(
                div()
                    .text_center()
                    .text_color(palette.text_tertiary)
                    .text_size(theme.typography.xs)
                    .child(prompt_text),
            )
            .when(show_trigger, |this| {
                let btn = Button::new("search-online-trigger")
                    .h(theme.space(30.0))
                    .px(px(12.0))
                    .text_size(theme.typography.base)
                    .icon(Icon::new(YeziIcon::Globe).size(px(14.0)))
                    .label(btn_label)
                    .on_click(move |_, _, cx| {
                        trigger_online_search(&store_trigger, force_ref, cx);
                    });
                let btn = if props.online_search_performed {
                    btn.secondary()
                } else {
                    btn.primary()
                };
                this.child(btn)
            })
            .into_any_element()
    });

    let loading_skeleton = (props.is_searching_online || props.is_loading_online_more).then(|| {
        v_flex()
            .id("search-online-skeleton")
            .w_full()
            .gap(px(4.0))
            .children((0..4).map(|_| {
                h_flex()
                    .key_context("skeleton")
                    .w_full()
                    .p(px(12.0))
                    .gap(px(12.0))
                    .items_center()
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .child(skeleton_box(px(40.0).into(), px(40.0).into(), cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .child(div().mb(px(8.0)).child(skeleton_box(
                                relative(0.38).into(),
                                px(12.0).into(),
                                cx,
                            )))
                            .child(skeleton_box(relative(0.78).into(), px(10.0).into(), cx)),
                    )
            }))
    });

    let footer_controls = (visible_count > 0 && more_error.is_none()).then(|| {
        if props.online_has_more {
            let busy = props.is_searching_online || props.is_loading_online_more;
            let status_hint = if busy {
                t(locale, "search.online_loading_more").to_string()
            } else {
                t(locale, "search.online_armed_more").to_string()
            };
            let count_hint = t_args(
                locale,
                "search.online_armed_hint",
                &[("count", &visible_count.to_string())],
            );
            let btn_label = if busy {
                t(locale, "featured.feed_loading").to_string()
            } else {
                t(locale, "search.online_load_more").to_string()
            };
            v_flex()
                .id("online-armed-boundary")
                .w_full()
                .mt(px(4.0))
                .mb(px(8.0))
                .px(px(16.0))
                .pt(px(12.0))
                .pb(px(12.0))
                .items_center()
                .rounded(theme.radii.md)
                .border_1()
                .border_dashed()
                .border_color(palette.border_default)
                .bg(palette.bg_hover)
                .child(
                    h_flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.base)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(
                            Icon::new(YeziIcon::ChevronsDown)
                                .size(px(15.0))
                                .text_color(palette.brand_primary),
                        )
                        .child(div().child(status_hint))
                        .child(
                            Icon::new(YeziIcon::ChevronsDown)
                                .size(px(15.0))
                                .text_color(palette.brand_primary),
                        ),
                )
                .child(
                    div()
                        .mt(px(6.0))
                        .text_color(palette.text_tertiary)
                        .text_size(theme.typography.xs)
                        .child(count_hint),
                )
                .child(
                    div().mt(px(8.0)).child(
                        Button::new("search-online-load-more")
                            .debug_selector(|| "online-more".into())
                            .secondary()
                            .h(theme.space(30.0))
                            .px(px(12.0))
                            .text_size(theme.typography.base)
                            .disabled(busy)
                            .label(btn_label)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.request_more(seq, page, PageIntent::Button, cx)
                                });
                            }),
                    ),
                )
                .into_any_element()
        } else {
            div()
                .id("search-online-end")
                .w_full()
                .pt(px(8.0))
                .pb(px(28.0))
                .flex()
                .justify_center()
                .text_color(palette.text_tertiary)
                .text_size(theme.typography.xs)
                .child(t_args(
                    locale,
                    "search.online_end",
                    &[("count", &visible_count.to_string())],
                ))
                .into_any_element()
        }
    });

    v_flex()
        .id("search-online-section")
        .w_full()
        .mt(px(28.0))
        .child(
            h_flex()
                .mb(px(8.0))
                .items_center()
                .gap(px(6.0))
                .child(
                    Icon::new(YeziIcon::Globe)
                        .size(px(16.0))
                        .text_color(palette.text_primary),
                )
                .child(
                    div()
                        .text_color(palette.text_primary)
                        .text_size(theme.typography.base)
                        .font_weight(FONT_WEIGHT_SEMIBOLD)
                        .child(t(locale, "search.online_results").to_string()),
                )
                .when(count_ready, |row| row.child(CountBadge::new(visible_count))),
        )
        .when_some(header_error, |this, b| {
            this.child(div().mb(px(8.0)).child(b))
        })
        .when(visible_count > 0, |this| this.child(cards))
        .when_some(empty_or_trigger, |this, el| this.child(el))
        .when_some(loading_skeleton, |this, skel| this.child(skel))
        .when_some(footer_error, |this, b| this.child(b))
        .when_some(footer_controls, |this, footer| this.child(footer))
        .when(can_pull, |this| {
            // 在线段是滚动内容最后一项；子元素先于外层 ViewShell 处理滚轮，
            // 读取的是本次滚动前的位置，首次滚到底不会自动续页。
            this.on_scroll(move |event, window, cx| {
                let delta = event.delta.pixel_delta(window.line_height());
                if delta.y >= px(-4.) || delta.x.abs() > delta.y.abs() {
                    return;
                }
                let Some(shell) = ViewShell::try_global(cx) else {
                    return;
                };
                let shell = shell.read(cx);
                let remaining =
                    f32::from(shell.scroll_handle().max_offset().y) - shell.current_scroll_y();
                if remaining <= 0.5 {
                    let _ = pull_view.update(cx, |this, cx| {
                        this.request_more(seq, page, PageIntent::Pull, cx)
                    });
                }
            })
        })
        .into_any_element()
}
