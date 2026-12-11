//! 设置第 5 节：用户画像与隐私控制（`AffinityPrivacySection`，锚点 `#settings-affinity`）：
//! 本地信号源 / GitHub 信号源独立开关、画像统计摘要、增量同步及推荐反馈清空（二次确认）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    normalize_interest_seeds, ordered_categories, toggle_category, CountBadge, FeedbackState,
    InlineConfirmState, InlineNotice, InterestChips, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;
use yezi_core::services::recommend::AffinityProfileSummary;

pub fn matches_affinity_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {}",
        t(locale, "settings.affinity_profile"),
        t(locale, "affinity_privacy.title"),
        t(locale, "affinity_privacy.local_source"),
        t(locale, "affinity_privacy.github_source"),
        t(locale, "affinity_privacy.interests_title"),
        t(locale, "affinity_privacy.clear_feedback_btn"),
        "affinity privacy profile signal recommendation feedback 方向 重新选择 兴趣 画像 推荐 偏好 隐私 directions reselect interests",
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
    crate::utils::time::format_utc_datetime(epoch_secs)
}

pub struct AffinityPrivacySection {
    app_store: Entity<AppStore>,
    affinity_focus: FocusHandle,
    summary: Option<AffinityProfileSummary>,
    loaded: bool,
    syncing: bool,
    saving_interests: bool,
    editing_interests: bool,
    draft_interests: BTreeSet<String>,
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
            saving_interests: false,
            editing_interests: false,
            draft_interests: BTreeSet::new(),
            notice,
            clear_confirm,
            highlighted: false,
            _subs: subs,
        };
        sec.reload_summary(cx);
        sec
    }

    fn is_busy(&self) -> bool {
        self.syncing || self.saving_interests
    }

    pub(crate) fn current_interest_list(&self) -> Vec<String> {
        let seeds = self
            .summary
            .as_ref()
            .map(|s| s.interest_seeds.as_slice())
            .unwrap_or(&[]);
        ordered_categories(&normalize_interest_seeds(seeds))
    }

    pub(crate) fn is_interests_dirty(&self) -> bool {
        self.current_interest_list() != ordered_categories(&self.draft_interests)
    }

    pub(crate) fn open_interests_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.draft_interests = self.current_interest_list().into_iter().collect();
        self.editing_interests = true;
        cx.notify();
    }

    pub(crate) fn cancel_interests_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.editing_interests = false;
        cx.notify();
    }

    pub(crate) fn toggle_draft_interest(&mut self, cat: &str, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.draft_interests = toggle_category(&self.draft_interests, cat);
        cx.notify();
    }

    pub(crate) fn save_interests(&mut self, categories: Vec<String>, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let saved_cats = ordered_categories(&normalize_interest_seeds(&categories));
        let cats_for_core = saved_cats.clone();
        self.saving_interests = true;
        self.notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().save_interest_seeds(cats_for_core) },
            move |this, res, cx| {
                this.saving_interests = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(()) => {
                        if let Some(sum) = this.summary.as_mut() {
                            sum.interest_seeds = saved_cats.clone();
                        }
                        this.editing_interests = false;
                        this.notify_affinity_updated(cx);
                        let key = if saved_cats.is_empty() {
                            "affinity_privacy.interests_cleared"
                        } else {
                            "affinity_privacy.interests_saved"
                        };
                        this.notice.update(cx, |n, cx| {
                            n.show(t(locale, key).to_string(), NoticeTone::Success, cx)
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
        if self.is_busy() {
            return;
        }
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
        if self.is_busy() {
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
        if self.is_busy() {
            return;
        }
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
        let busy = self.is_busy();
        let current_interests = self.current_interest_list();
        let has_interests = !current_interests.is_empty();
        let interests_dirty = self.is_interests_dirty();
        let editing_interests = self.editing_interests;
        let draft_interests = self.draft_interests.clone();

        let interests_row = v_flex()
            .id("affinity-interests-row")
            .w_full()
            .pt(px(10.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .gap(px(10.0))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .flex_wrap()
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Compass)
                                    .size(px(14.0))
                                    .text_color(palette.text_secondary),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.sm)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_primary)
                                    .child(
                                        t(locale, "affinity_privacy.interests_title").to_string(),
                                    ),
                            ),
                    )
                    .when(!editing_interests, |this| {
                        this.child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .when(has_interests, |row| {
                                    row.child(
                                        Button::new("affinity-clear-interests-btn")
                                            .secondary()
                                            .xsmall()
                                            .compact()
                                            .disabled(busy)
                                            .label(
                                                t(locale, "affinity_privacy.clear_interests_btn")
                                                    .to_string(),
                                            )
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_interests(Vec::new(), cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new("affinity-edit-interests-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy)
                                        .label(
                                            if has_interests {
                                                t(locale, "affinity_privacy.reselect_interests_btn")
                                            } else {
                                                t(locale, "affinity_privacy.select_interests_btn")
                                            }
                                            .to_string(),
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.open_interests_editor(cx);
                                        })),
                                ),
                        )
                    }),
            )
            .when(editing_interests, |this| {
                let entity_toggle = cx.entity().downgrade();
                this.child(
                    v_flex()
                        .id("affinity-interests-editor")
                        .w_full()
                        .gap(px(10.0))
                        .child(
                            InterestChips::new(draft_interests, move |cat, _, cx| {
                                let _ = entity_toggle.update(cx, |this, cx| {
                                    this.toggle_draft_interest(cat, cx);
                                });
                            })
                            .disabled(busy)
                            .id_prefix("affinity-interest-chip"),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    Button::new("affinity-save-interests-btn")
                                        .primary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy || !interests_dirty)
                                        .label(t(locale, "common.save").to_string())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let cats = ordered_categories(&this.draft_interests);
                                            this.save_interests(cats, cx);
                                        })),
                                )
                                .child(
                                    Button::new("affinity-cancel-interests-btn")
                                        .secondary()
                                        .xsmall()
                                        .compact()
                                        .disabled(busy)
                                        .label(t(locale, "common.cancel").to_string())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_interests_editor(cx);
                                        })),
                                ),
                        ),
                )
            });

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
                            .disabled(busy)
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
                            .disabled(busy)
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
                            .disabled(busy)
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
            .child(interests_row)
            .when_some(dashboard, |this, el| this.child(el))
            .child(
                h_flex().w_full().justify_end().pt(px(4.0)).child(
                    Button::new("affinity-clear-feedback")
                        .danger()
                        .xsmall()
                        .compact()
                        .disabled(busy)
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
    use yezi_core::services::recommend::AffinityCategoryStat;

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

    #[test]
    fn affinity_search_matches_interest_direction_keywords() {
        for q in [
            "方向",
            "重新选择",
            "感兴趣的方向",
            "directions",
            "reselect",
            "Interest directions",
        ] {
            assert!(
                matches_affinity_search(q, Locale::ZhCn)
                    || matches_affinity_search(q, Locale::EnUs),
                "expected query '{q}' to match affinity search"
            );
        }
    }

    #[gpui::test]
    fn affinity_interests_reselect_cancel_save_and_clear_roundtrip(cx: &mut gpui::TestAppContext) {
        use gpui::{size, AppContext as _, VisualTestContext};
        use gpui_component::Root;
        use yezi_core::runtime::BootstrapOptions;

        cx.executor().allow_parking();
        let tokio = crate::app_runtime::build_tokio_runtime().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut opts = BootstrapOptions::new(tokio.handle().clone());
        opts.data_dir = Some(dir.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = crate::app_runtime::bootstrap_core(&tokio, opts).unwrap();
        core.social()
            .save_interest_seeds(vec!["dev".to_string(), "games".to_string()])
            .unwrap();

        let (store, section, handle) = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::ZhCn);
            crate::theme::init(cx);
            YeziGlobal::init(cx, Arc::clone(&core), tokio);
            let store = AppStore::init(cx);
            let mut sec_slot = None;
            let st_win = store.clone();
            let handle = cx
                .open_window(Default::default(), |window, cx| {
                    let s = cx.new(|cx| AffinityPrivacySection::new(st_win, cx));
                    sec_slot = Some(s.clone());
                    cx.new(|cx| Root::new(s, window, cx))
                })
                .unwrap();
            (store, sec_slot.unwrap(), handle)
        });

        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(900.0), px(700.0)));
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        let event_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let event_counter = Arc::clone(&event_count);
        let _sub = cx.update(|cx| {
            cx.subscribe(&store, move |_, ev: &AppEvent, _| {
                if matches!(ev, AppEvent::AffinityUpdated) {
                    event_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                }
            })
        });

        cx.read(|cx| {
            let s = section.read(cx);
            assert_eq!(s.current_interest_list(), vec!["dev", "games"]);
            assert!(!s.editing_interests);
        });

        // 1. 打开编辑区：预填既有方向且未修改时 dirty == false
        section.update(&mut vcx, |s, cx| {
            s.open_interests_editor(cx);
            assert!(s.editing_interests);
            assert!(!s.is_interests_dirty());
            assert!(s.draft_interests.contains("dev"));
            assert!(s.draft_interests.contains("games"));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        // 2. 勾选变更后 dirty == true，取消后不写库且关闭编辑区
        section.update(&mut vcx, |s, cx| {
            s.toggle_draft_interest("media", cx);
            assert!(s.is_interests_dirty());
            s.cancel_interests_editor(cx);
            assert!(!s.editing_interests);
        });
        assert_eq!(
            core.social()
                .get_affinity_profile_summary()
                .unwrap()
                .interest_seeds,
            vec!["dev", "games"]
        );

        // 3. 重新打开，取消 games、勾选 media 并保存：按 OFFICIAL_CATEGORIES 顺序提交、写库并广播事件
        let mut expected_save = Vec::new();
        section.update(&mut vcx, |s, cx| {
            s.open_interests_editor(cx);
            s.toggle_draft_interest("games", cx);
            s.toggle_draft_interest("media", cx);
            expected_save = ordered_categories(&s.draft_interests);
            assert_eq!(expected_save, vec!["media", "dev"]);
            s.save_interests(expected_save.clone(), cx);
        });
        cx.run_until_parked();

        assert_eq!(
            core.social()
                .get_affinity_profile_summary()
                .unwrap()
                .interest_seeds,
            vec!["dev", "media"]
        );
        cx.read(|cx| {
            let s = section.read(cx);
            assert!(!s.editing_interests);
            assert_eq!(s.current_interest_list(), vec!["media", "dev"]);
            let fb = s.notice.read(cx).feedback().cloned().expect("notice");
            assert_eq!(fb.tone, NoticeTone::Success);
            assert_eq!(
                fb.text.as_ref(),
                t(Locale::ZhCn, "affinity_privacy.interests_saved")
            );
        });
        assert!(event_count.load(std::sync::atomic::Ordering::SeqCst) >= 1);

        // 4. 一键清空兴趣方向：写空数组并广播事件
        let before_clear_events = event_count.load(std::sync::atomic::Ordering::SeqCst);
        section.update(&mut vcx, |s, cx| {
            s.save_interests(Vec::new(), cx);
        });
        cx.run_until_parked();

        assert!(core
            .social()
            .get_affinity_profile_summary()
            .unwrap()
            .interest_seeds
            .is_empty());
        cx.read(|cx| {
            let s = section.read(cx);
            assert!(s.current_interest_list().is_empty());
            let fb = s.notice.read(cx).feedback().cloned().expect("notice");
            assert_eq!(fb.tone, NoticeTone::Success);
            assert_eq!(
                fb.text.as_ref(),
                t(Locale::ZhCn, "affinity_privacy.interests_cleared")
            );
        });
        assert!(event_count.load(std::sync::atomic::Ordering::SeqCst) > before_clear_events);
    }
}
