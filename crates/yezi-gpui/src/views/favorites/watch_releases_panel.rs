//! 关注应用的新版本提醒面板（`WatchReleasesPanel`）。

use crate::assets::YeziIcon;
use crate::components::{AppIconFrame, AppIconFrameSize, CountBadge, StatusTag};
use crate::i18n::{t, Locale};
use crate::stores::{is_local_image_path, is_remote_http_url, AppStore, OpenModal};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Icon, Sizable as _};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{AppSummary, WatchUpdatedPayload};

/// 按关注签相同的 `selected_platforms` 与页内 `search_query` 过滤待处理提醒；
/// 已在 `pool_apps` 内的提醒必须出现在当前可见的 `watched_apps` 中，不在池内的按搜索词匹配。
pub fn filter_visible_watch_notifications(
    notifications: &[WatchUpdatedPayload],
    pool_apps: &[AppSummary],
    visible_watched_apps: &[AppSummary],
    search_query: &str,
) -> Vec<WatchUpdatedPayload> {
    let pool_ids: HashSet<String> = pool_apps
        .iter()
        .map(|a| canonical_lookup_id(&a.core.id))
        .filter(|k| !k.is_empty())
        .collect();
    let visible_ids: HashSet<String> = visible_watched_apps
        .iter()
        .map(|a| canonical_lookup_id(&a.core.id))
        .filter(|k| !k.is_empty())
        .collect();
    let q = search_query.trim().to_lowercase();

    notifications
        .iter()
        .filter(|n| {
            let key = canonical_lookup_id(&n.app_id);
            if pool_ids.contains(&key) {
                return visible_ids.contains(&key);
            }
            if q.is_empty() {
                return true;
            }
            n.app_id.to_lowercase().contains(&q)
        })
        .cloned()
        .collect()
}

pub fn render_watch_releases_panel(
    notifications: &[WatchUpdatedPayload],
    pool_apps: &[AppSummary],
    installed_ids: &HashSet<String>,
    app_store: Entity<AppStore>,
    locale: Locale,
    theme: &YeziTheme,
) -> Option<AnyElement> {
    if notifications.is_empty() {
        return None;
    }
    let palette = &theme.palette;
    let pool_by_id: HashMap<String, &AppSummary> = pool_apps
        .iter()
        .map(|a| (canonical_lookup_id(&a.core.id), a))
        .collect();

    Some(
        v_flex()
            .id("watch-releases-panel")
            .w_full()
            .gap(px(8.0))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        Icon::new(YeziIcon::BellRing)
                            .size(px(13.0))
                            .text_color(palette.text_secondary),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "favorites.watch_updates_title").to_string()),
                    )
                    .child(CountBadge::new(notifications.len())),
            )
            .child(
                v_flex()
                    .w_full()
                    .rounded(theme.radii.lg)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .bg(palette.bg_card)
                    .overflow_hidden()
                    .children(notifications.iter().map(|n| {
                        let key = canonical_lookup_id(&n.app_id);
                        let entry = pool_by_id.get(&key).copied();
                        let display_name = entry
                            .map(|e| e.core.name.clone())
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| n.app_id.clone());
                        let raw_icon = entry.map(|e| e.core.icon.as_str()).unwrap_or("");
                        let mut icon_frame = AppIconFrame::new(display_name.clone())
                            .app_id(n.app_id.clone())
                            .size(AppIconFrameSize::Sm);
                        if is_remote_http_url(raw_icon) {
                            icon_frame = icon_frame.remote_url_hint(raw_icon.to_string());
                        } else if !raw_icon.is_empty() {
                            let p = PathBuf::from(raw_icon);
                            if is_local_image_path(&p) {
                                icon_frame = icon_frame.local_path(Some(p));
                            }
                        }

                        let can_update = installed_ids.contains(&key);
                        let detail_id = n.app_id.clone();
                        let store_detail = app_store.clone();
                        let detail_btn_id = n.app_id.clone();
                        let store_detail_btn = app_store.clone();
                        let update_id = n.app_id.clone();
                        let store_update = app_store.clone();
                        let dismiss_id = n.app_id.clone();
                        let store_dismiss = app_store.clone();

                        h_flex()
                            .id(SharedString::from(format!("watch-rel-{}", n.app_id)))
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .px(px(14.0))
                            .py(px(9.0))
                            .border_b_1()
                            .border_color(palette.border_subtle)
                            .hover(|s| s.bg(palette.bg_hover))
                            .on_click(move |_, _, cx| {
                                store_detail.update(cx, |s, cx| {
                                    s.open_modal(
                                        OpenModal::AppDetail {
                                            app_id: detail_id.clone(),
                                            force_refresh: false,
                                        },
                                        cx,
                                    );
                                });
                            })
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(icon_frame)
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(theme.typography.base)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(display_name),
                                    )
                                    .child(
                                        StatusTag::new(n.version.clone()).tone(NoticeTone::Success),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .when(can_update, |this| {
                                        this.child(
                                            Button::new(SharedString::from(format!(
                                                "watch-upd-{}",
                                                n.app_id
                                            )))
                                            .primary()
                                            .xsmall()
                                            .compact()
                                            .label(t(locale, "favorites.watch_update_btn"))
                                            .on_click(move |_, _, cx| {
                                                cx.stop_propagation();
                                                store_update.update(cx, |s, cx| {
                                                    s.apply_update(&update_id, cx);
                                                });
                                            }),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "watch-view-{}",
                                            n.app_id
                                        )))
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .label(t(locale, "favorites.watch_view"))
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                store_detail_btn.update(cx, |s, cx| {
                                                    s.open_modal(
                                                        OpenModal::AppDetail {
                                                            app_id: detail_btn_id.clone(),
                                                            force_refresh: false,
                                                        },
                                                        cx,
                                                    );
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!(
                                            "watch-dismiss-{}",
                                            n.app_id
                                        )))
                                        .ghost()
                                        .xsmall()
                                        .compact()
                                        .label(t(locale, "favorites.dismiss_watch"))
                                        .on_click(
                                            move |_, _, cx| {
                                                cx.stop_propagation();
                                                store_dismiss.update(cx, |s, cx| {
                                                    s.dismiss_watch_notification(&dismiss_id, cx);
                                                });
                                            },
                                        ),
                                    ),
                            )
                    })),
            )
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::models::AppCore;

    fn app(id: &str, name: &str) -> AppSummary {
        AppSummary {
            core: AppCore {
                id: id.to_string(),
                name: name.to_string(),
                description_en: None,
                owner: "acme".to_string(),
                repo: id.split('/').nth(1).unwrap_or(id).to_string(),
                icon: String::new(),
                icon_bg: String::new(),
                description: String::new(),
                stars: 0,
                forks: 0,
                license: String::new(),
                latest_version: String::new(),
                category: "dev".to_string(),
                category_name: "dev".to_string(),
                is_verified: false,
                forge: None,
                forge_host: None,
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(true),
                source: None,
                status: None,
                added_at: None,
                alternatives: Vec::new(),
            },
        }
    }

    #[test]
    fn watch_releases_panel_filters_by_platform_and_search_with_matching_count() {
        let win_app = app("acme/win-tool", "WinTool");
        let mac_app = app("acme/mac-tool", "MacTool");
        let pool = vec![win_app.clone(), mac_app.clone()];
        let visible_watched = vec![win_app]; // MacTool filtered out by platform or search

        let notifs = vec![
            WatchUpdatedPayload {
                app_id: "acme/win-tool".to_string(),
                version: "v2.0.0".to_string(),
            },
            WatchUpdatedPayload {
                app_id: "acme/mac-tool".to_string(),
                version: "v3.0.0".to_string(),
            },
            WatchUpdatedPayload {
                app_id: "acme/extra".to_string(),
                version: "v1.1.0".to_string(),
            },
        ];

        // No search query: win-tool (visible) + extra (not in pool) remain -> count = 2
        let filtered = filter_visible_watch_notifications(&notifs, &pool, &visible_watched, "");
        assert_eq!(filtered.len(), 2);
        assert_eq!(filtered[0].app_id, "acme/win-tool");
        assert_eq!(filtered[1].app_id, "acme/extra");

        // With search query "win": only win-tool remains -> count = 1
        let searched = filter_visible_watch_notifications(&notifs, &pool, &visible_watched, "win");
        assert_eq!(searched.len(), 1);
        assert_eq!(searched[0].app_id, "acme/win-tool");
    }
}
