//! 设置第 5 节：用户画像与隐私控制（`AffinityPrivacySection`，锚点 `#settings-affinity`）：
//! 本地信号源 / GitHub 信号源独立开关、画像统计摘要、增量同步及推荐反馈清空（二次确认）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{CountBadge, FeedbackState, InlineConfirmState, InlineNotice, StatusTag};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::sync::Arc;
use std::time::Duration;
use yezi_core::services::catalog_feed::AffinityProfileSummary;

pub fn matches_affinity_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {}",
        t(locale, "settings.affinity_profile"),
        t(locale, "affinity_privacy.title"),
        t(locale, "affinity_privacy.local_source"),
        t(locale, "affinity_privacy.github_source"),
        t(locale, "affinity_privacy.clear_feedback_btn"),
        "affinity privacy profile signal recommendation feedback",
    )
    .to_lowercase();
    hay.contains(&q)
}

/// 画像看板的计数项（标签 + `CountBadge`，见 `docs/count-display.md` 形态 A）。
pub fn affinity_count_items(sum: &AffinityProfileSummary) -> Vec<(&'static str, usize)> {
    vec![
        ("affinity_privacy.label_favorites", sum.favorites_count),
        ("affinity_privacy.label_watched", sum.watched_count),
        ("affinity_privacy.label_installed", sum.installed_count),
        ("affinity_privacy.label_viewed", sum.viewed_count),
        ("affinity_privacy.label_searches", sum.search_query_count),
        ("affinity_privacy.label_feedback", sum.feedback_count),
        ("affinity_privacy.label_starred", sum.starred_repo_count),
        ("affinity_privacy.label_forked", sum.forked_repo_count),
        ("affinity_privacy.label_owned", sum.owned_repo_count),
    ]
}

/// 画像看板的列表项（偏好分类 / 偏好语言 / 兴趣方向），空列表不渲染。
pub fn affinity_list_items(sum: &AffinityProfileSummary) -> Vec<(&'static str, String)> {
    let categories: Vec<String> = sum
        .top_categories
        .iter()
        .map(|c| c.category.clone())
        .filter(|c| !c.trim().is_empty())
        .collect();
    [
        ("affinity_privacy.top_categories", categories),
        ("affinity_privacy.top_languages", sum.top_languages.clone()),
        (
            "affinity_privacy.interest_seeds",
            sum.interest_seeds.clone(),
        ),
    ]
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .map(|(key, items)| (key, items.join(" · ")))
    .collect()
}

/// 将 Unix 秒级时间戳格式化为 `YYYY-MM-DD HH:MM`（UTC）。
pub fn format_synced_at(epoch_secs: i64) -> String {
    let days = epoch_secs.div_euclid(86_400);
    let secs = epoch_secs.rem_euclid(86_400);
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

pub struct AffinityPrivacySection {
    app_store: Entity<AppStore>,
    affinity_focus: FocusHandle,
    summary: Option<AffinityProfileSummary>,
    loaded: bool,
    syncing: bool,
    notice: Entity<FeedbackState>,
    clear_confirm: Entity<InlineConfirmState>,
    highlighted: bool,
    _subs: Vec<Subscription>,
}

impl Focusable for AffinityPrivacySection {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.affinity_focus.clone()
    }
}

impl AffinityPrivacySection {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let clear_confirm = cx.new(|_| InlineConfirmState::new(Duration::from_millis(2400)));
        let notice = cx.new(|_| FeedbackState::new());
        let subs = vec![
            cx.observe(&clear_confirm, |_, _, cx| cx.notify()),
            cx.observe(&notice, |_, _, cx| cx.notify()),
            cx.subscribe(&app_store, |this, _, ev: &AppEvent, cx| {
                if matches!(ev, AppEvent::AffinityUpdated | AppEvent::DataImported) {
                    this.reload_summary(cx);
                    cx.notify();
                }
            }),
        ];
        let mut sec = Self {
            app_store,
            affinity_focus: cx.focus_handle(),
            summary: None,
            loaded: false,
            syncing: false,
            notice,
            clear_confirm,
            highlighted: false,
            _subs: subs,
        };
        sec.reload_summary(cx);
        sec
    }

    pub fn set_highlighted(
        &mut self,
        highlighted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.highlighted = highlighted;
        if highlighted {
            window.focus(&self.affinity_focus, cx);
        }
        cx.notify();
    }

    pub fn reload_summary(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.loaded = true;
        if let Ok(sum) = global.core.social().get_affinity_profile_summary() {
            self.summary = Some(sum);
        }
    }

    fn toggle_setting(&mut self, key: &str, next_val: bool, cx: &mut Context<Self>) {
        self.notice.update(cx, |n, cx| n.clear(cx));
        let res = self.app_store.update(cx, |s, cx| {
            s.save_setting(key, if next_val { "true" } else { "false" }, None, cx)
        });
        match res {
            Ok(()) => self.notify_affinity_updated(cx),
            Err(err) => {
                let msg = t_args(
                    Locale::current(cx),
                    "affinity_privacy.action_failed",
                    &[("error", err.as_str())],
                );
                self.notice
                    .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
            }
        }
        cx.notify();
    }

    /// 画像或信号源变更后广播 `AffinityUpdated`（本节经订阅重载摘要，推荐流随之刷新）。
    fn notify_affinity_updated(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.trigger_app_event(AppEvent::AffinityUpdated, cx);
        });
        self.reload_summary(cx);
    }

    fn handle_sync(&mut self, cx: &mut Context<Self>) {
        if self.syncing {
            return;
        }
        let settings = self.app_store.read(cx).library.settings.clone();
        let locale = Locale::current(cx);
        if !settings.enable_github_affinity {
            self.notice.update(cx, |n, cx| {
                n.show(
                    t(locale, "affinity_privacy.sync_disabled_hint").to_string(),
                    NoticeTone::Warning,
                    cx,
                )
            });
            cx.notify();
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.syncing = true;
        self.notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().sync_affinity_signals().await },
            |this, res, cx| {
                this.syncing = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(_) => {
                        this.notify_affinity_updated(cx);
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t(locale, "affinity_privacy.sync_ok").to_string(),
                                NoticeTone::Success,
                                cx,
                            )
                        });
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(
                                    locale,
                                    "affinity_privacy.action_failed",
                                    &[("error", msg.as_str())],
                                ),
                                NoticeTone::Error,
                                cx,
                            )
                        });
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    fn handle_clear_feedback(&mut self, cx: &mut Context<Self>) {
        if !self.clear_confirm.read(cx).is_confirming() {
            self.clear_confirm.update(cx, |t, cx| t.begin(cx));
            return;
        }
        self.clear_confirm.update(cx, |t, cx| t.reset(cx));
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.social().clear_feed_feedback() {
            Ok(count) => {
                let cnt = count.to_string();
                self.notify_affinity_updated(cx);
                self.notice.update(cx, |n, cx| {
                    n.show(
                        t_args(
                            locale,
                            "affinity_privacy.clear_feedback_ok",
                            &[("count", cnt.as_str())],
                        ),
                        NoticeTone::Success,
                        cx,
                    )
                });
            }
            Err(err) => {
                let msg = err.to_string();
                self.notice.update(cx, |n, cx| {
                    n.show(
                        t_args(
                            locale,
                            "affinity_privacy.action_failed",
                            &[("error", msg.as_str())],
                        ),
                        NoticeTone::Error,
                        cx,
                    )
                });
            }
        }
        cx.notify();
    }
}

impl Render for AffinityPrivacySection {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.loaded {
            self.reload_summary(cx);
        }
        let locale = Locale::current(cx);
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let settings = self.app_store.read(cx).library.settings.clone();
        let confirming_clear = self.clear_confirm.read(cx).is_confirming();

        let dashboard: Option<AnyElement> = self.summary.as_ref().map(|sum| {
            let synced = match sum.last_synced_at {
                Some(ts) => t_args(
                    locale,
                    "affinity_privacy.last_synced",
                    &[("time", format_synced_at(ts).as_str())],
                ),
                None => t(locale, "affinity_privacy.never_synced").to_string(),
            };
            v_flex()
                .w_full()
                .gap(px(8.0))
                .child(h_flex().w_full().flex_wrap().gap(px(6.0)).children(
                    affinity_count_items(sum).into_iter().map(|(key, count)| {
                        h_flex()
                            .id(SharedString::from(format!("affinity-stat-{key}")))
                            .items_center()
                            .gap(px(6.0))
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(palette.border_subtle)
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, key).to_string()),
                            )
                            .child(CountBadge::new(count))
                    }),
                ))
                .children(affinity_list_items(sum).into_iter().map(|(key, items)| {
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_secondary)
                        .child(t_args(locale, key, &[("items", items.as_str())]))
                }))
                .child(
                    div()
                        .text_size(theme.typography.xs)
                        .text_color(palette.text_tertiary)
                        .child(synced),
                )
                .into_any_element()
        });

        v_flex()
            .id("settings-affinity")
            .track_focus(&self.affinity_focus)
            .w_full()
            .p(px(16.0))
            .rounded(theme.radii.lg)
            .border_1()
            .border_color(if self.highlighted {
                palette.border_nav_active
            } else {
                palette.border_subtle
            })
            .bg(palette.bg_card)
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(theme.typography.base)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_primary)
                                    .child(t(locale, "settings.affinity_profile").to_string()),
                            )
                            .child(StatusTag::new(t(locale, "affinity_privacy.local_badge"))),
                    )
                    .child(
                        Button::new("affinity-sync-btn")
                            .secondary()
                            .xsmall()
                            .compact()
                            .disabled(self.syncing)
                            .icon(Icon::new(YeziIcon::RefreshCw).size(px(12.0)))
                            .label(if self.syncing {
                                t(locale, "affinity_privacy.syncing")
                            } else {
                                t(locale, "affinity_privacy.sync_btn")
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.handle_sync(cx);
                            })),
                    ),
            )
            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                this.child(InlineNotice::new(entry.tone, entry.text))
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .py(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "affinity_privacy.local_source").to_string()),
                    )
                    .child({
                        let enabled = settings.enable_local_affinity;
                        let btn = Button::new("affinity-toggle-local")
                            .xsmall()
                            .compact()
                            .label(if enabled {
                                t(locale, "affinity_privacy.source_on")
                            } else {
                                t(locale, "affinity_privacy.source_off")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_setting("enable_local_affinity", !enabled, cx);
                            }));
                        if enabled {
                            btn.primary()
                        } else {
                            btn.secondary()
                        }
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .py(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_primary)
                            .child(t(locale, "affinity_privacy.github_source").to_string()),
                    )
                    .child({
                        let enabled = settings.enable_github_affinity;
                        let btn = Button::new("affinity-toggle-github")
                            .xsmall()
                            .compact()
                            .label(if enabled {
                                t(locale, "affinity_privacy.source_on")
                            } else {
                                t(locale, "affinity_privacy.source_off")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_setting("enable_github_affinity", !enabled, cx);
                            }));
                        if enabled {
                            btn.primary()
                        } else {
                            btn.secondary()
                        }
                    }),
            )
            .when_some(dashboard, |this, el| this.child(el))
            .child(
                h_flex().w_full().justify_end().pt(px(4.0)).child(
                    Button::new("affinity-clear-feedback")
                        .danger()
                        .xsmall()
                        .compact()
                        .label(if confirming_clear {
                            t(locale, "affinity_privacy.clear_feedback_confirm")
                        } else {
                            t(locale, "affinity_privacy.clear_feedback_btn")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.handle_clear_feedback(cx);
                        })),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_core::services::catalog_feed::AffinityCategoryStat;

    fn summary() -> AffinityProfileSummary {
        AffinityProfileSummary {
            enabled: true,
            local_enabled: true,
            github_enabled: true,
            starred_repo_count: 7,
            forked_repo_count: 8,
            owned_repo_count: 9,
            favorites_count: 1,
            watched_count: 2,
            top_categories: vec![AffinityCategoryStat {
                category: "dev".to_string(),
                weight: 1.0,
            }],
            top_languages: vec!["Rust".to_string(), "Go".to_string()],
            last_synced_at: Some(0),
            installed_count: 3,
            viewed_count: 4,
            search_query_count: 5,
            interest_seeds: Vec::new(),
            feedback_count: 6,
            signal_count: 0,
        }
    }

    #[test]
    fn dashboard_covers_all_counts_and_non_empty_lists() {
        let sum = summary();
        let counts: Vec<usize> = affinity_count_items(&sum)
            .into_iter()
            .map(|(_, c)| c)
            .collect();
        assert_eq!(counts, vec![1, 2, 3, 4, 5, 6, 7, 8, 9]);
        let lists = affinity_list_items(&sum);
        assert_eq!(
            lists,
            vec![
                ("affinity_privacy.top_categories", "dev".to_string()),
                ("affinity_privacy.top_languages", "Rust · Go".to_string()),
            ]
        );
        for (key, _) in affinity_count_items(&sum) {
            assert!(!t(Locale::ZhCn, key).contains("{{count}}"), "{key}");
        }
    }

    #[test]
    fn synced_at_formats_as_utc_datetime() {
        assert_eq!(format_synced_at(0), "1970-01-01 00:00");
        assert_eq!(format_synced_at(1_700_000_000), "2023-11-14 22:13");
    }
}
