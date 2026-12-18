//! 设置第 5 节：用户画像与隐私控制（`AffinityPrivacySection`，锚点 `#settings-affinity`）：
//! 本地信号源 / GitHub 信号源独立开关、感兴趣的方向重选与清空、画像统计摘要、增量同步及推荐反馈清空（二次确认）。

use super::affinity_interests_row::{AffinityInterestsRow, AffinityInterestsState};
use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    localized_category_label, normalize_interest_seeds, ordered_categories, CountBadge,
    FeedbackState, InlineConfirmState, InlineNotice, InlineNoticeSize, InlineNoticeVariant,
    SegmentedControl, SegmentedOption, SegmentedVariant,
};
use crate::i18n::{t, t_args, Locale};
use crate::stores::{AppEvent, AppStore};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM};
use crate::views::settings::{
    settings_col_row, settings_fill_button, settings_row_label, settings_section,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, transparent_black, AnyElement, AppContext as _, Context,
    Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, Window,
};
use gpui_component::{h_flex, v_flex, Icon};
use std::sync::Arc;
use std::time::Duration;
use yezi_core::services::recommend::AffinityProfileSummary;

pub fn matches_affinity_search(query: &str, locale: Locale) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!(
        "{} {} {} {} {} {} {} {}",
        t(locale, "settings.affinity_profile"),
        t(locale, "affinity_privacy.title"),
        t(locale, "affinity_privacy.local_source"),
        t(locale, "affinity_privacy.github_source"),
        t(locale, "affinity_privacy.interests_title"),
        t(locale, "affinity_privacy.interests_search_alias"),
        t(locale, "affinity_privacy.clear_feedback_btn"),
        "affinity privacy profile signal recommendation feedback 方向 重新选择 兴趣 画像 推荐 偏好 隐私 directions reselect interests",
    )
    .to_lowercase();
    hay.contains(&q)
}

/// 画像看板的计数项（标签 + `CountBadge`，见 `docs/guides/count-display.md` 形态 A）。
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
    summary_revision: u64,
    syncing: bool,
    interests: AffinityInterestsState,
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
            summary_revision: 0,
            syncing: false,
            interests: AffinityInterestsState::default(),
            notice,
            clear_confirm,
            highlighted: false,
            _subs: subs,
        };
        sec.reload_summary(cx);
        sec
    }

    fn is_busy(&self) -> bool {
        self.syncing || self.interests.saving
    }

    fn summary_seeds(&self) -> &[String] {
        self.summary
            .as_ref()
            .map(|s| s.interest_seeds.as_slice())
            .unwrap_or(&[])
    }

    pub(crate) fn current_interest_list(&self) -> Vec<String> {
        AffinityInterestsState::current_ordered(self.summary_seeds())
    }

    pub(crate) fn is_interests_dirty(&self) -> bool {
        self.interests.is_dirty(self.summary_seeds())
    }

    pub(crate) fn open_interests_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let seeds = self.summary_seeds().to_vec();
        self.interests.open(&seeds);
        cx.notify();
    }

    pub(crate) fn cancel_interests_editor(&mut self, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.interests.cancel();
        cx.notify();
    }

    pub(crate) fn toggle_draft_interest(&mut self, cat: &str, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.interests.toggle(cat);
        cx.notify();
    }

    fn show_action_failed(&mut self, err: &str, cx: &mut Context<Self>) {
        let msg = t_args(
            Locale::current(cx),
            "affinity_privacy.action_failed",
            &[("error", err)],
        );
        self.notice
            .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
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
        self.interests.saving = true;
        self.notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        spawn_core(
            cx,
            async move {
                let social = core.social();
                core.blocking(move || social.save_interest_seeds(cats_for_core))
                    .await
            },
            move |this, res, cx| {
                this.interests.saving = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(()) => {
                        this.interests.editing = false;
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
                    Err(err) => this.show_action_failed(&err.to_string(), cx),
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
        self.summary_revision = self.summary_revision.wrapping_add(1);
        let revision = self.summary_revision;
        let core = Arc::clone(&global.core);
        let social = core.social();
        spawn_core(
            cx,
            async move {
                core.blocking(move || social.get_affinity_profile_summary())
                    .await
            },
            move |section, result, cx| {
                if section.summary_revision == revision {
                    if let Ok(summary) = result {
                        section.summary = Some(summary);
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn toggle_setting(&mut self, key: &str, next_val: bool, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        self.notice.update(cx, |n, cx| n.clear(cx));
        let receipt = self.app_store.update(cx, |s, cx| {
            s.save_setting_with_ack(key, if next_val { "true" } else { "false" }, None, cx)
        });
        match receipt {
            Ok(receipt) => {
                cx.spawn(async move |this, cx| {
                    if let Ok(Err(error)) = receipt.await {
                        let _ =
                            this.update(cx, |section, cx| section.show_action_failed(&error, cx));
                    }
                })
                .detach();
            }
            Err(err) => self.show_action_failed(&err, cx),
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
                    Err(err) => this.show_action_failed(&err.to_string(), cx),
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
        let core = Arc::clone(&global.core);
        let social = core.social();
        self.syncing = true;
        spawn_core(
            cx,
            async move { core.blocking(move || social.clear_feed_feedback()).await },
            |this, result, cx| {
                this.syncing = false;
                match result {
                    Ok(count) => {
                        let count = count.to_string();
                        this.notify_affinity_updated(cx);
                        this.notice.update(cx, |n, cx| {
                            n.show(
                                t_args(
                                    Locale::current(cx),
                                    "affinity_privacy.clear_feedback_ok",
                                    &[("count", &count)],
                                ),
                                NoticeTone::Success,
                                cx,
                            );
                        });
                    }
                    Err(error) => this.show_action_failed(&error.to_string(), cx),
                }
                cx.notify();
            },
        )
        .detach();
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
        let editing_interests = self.interests.editing;
        let draft_interests = self.interests.draft.clone();

        let entity_open = cx.entity().downgrade();
        let entity_clear = cx.entity().downgrade();
        let entity_toggle = cx.entity().downgrade();
        let entity_save = cx.entity().downgrade();
        let entity_cancel = cx.entity().downgrade();
        let interests_row = AffinityInterestsRow::new(
            has_interests,
            editing_interests,
            busy,
            interests_dirty,
            draft_interests,
            move |_, cx| {
                let _ = entity_open.update(cx, |this, cx| this.open_interests_editor(cx));
            },
            move |_, cx| {
                let _ = entity_clear.update(cx, |this, cx| this.save_interests(Vec::new(), cx));
            },
            move |cat, _, cx| {
                let _ = entity_toggle.update(cx, |this, cx| this.toggle_draft_interest(cat, cx));
            },
            move |_, cx| {
                let _ = entity_save.update(cx, |this, cx| {
                    let cats = this.interests.draft_ordered();
                    this.save_interests(cats, cx);
                });
            },
            move |_, cx| {
                let _ = entity_cancel.update(cx, |this, cx| this.cancel_interests_editor(cx));
            },
        );

        let github_enabled = settings.enable_github_affinity;
        let local_enabled = settings.enable_local_affinity;
        let feedback_count = self.summary.as_ref().map(|s| s.feedback_count).unwrap_or(0);

        let dashboard: Option<AnyElement> = self.summary.as_ref().map(|sum| {
            let synced = match sum.last_synced_at {
                Some(ts) => t_args(
                    locale,
                    "affinity_privacy.last_synced",
                    &[("time", format_synced_at(ts).as_str())],
                ),
                None => t(locale, "affinity_privacy.never_synced").to_string(),
            };
            let stat_pill = |id: String, label: String, count: Option<usize>, dimmed: bool| {
                h_flex()
                    .id(SharedString::from(id))
                    .items_center()
                    .gap(px(5.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(theme.radii.xs)
                    .bg(palette.bg_fill_control)
                    .border_1()
                    .border_color(transparent_black())
                    .text_size(theme.typography.xs)
                    .font_weight(FONT_WEIGHT_MEDIUM)
                    .text_color(palette.text_secondary)
                    .when(dimmed, |s| s.opacity(0.5))
                    .child(label)
                    .when_some(count, |this, n| this.child(CountBadge::new(n)))
            };

            let github_tags = [
                ("affinity_privacy.label_starred", sum.starred_repo_count),
                ("affinity_privacy.label_forked", sum.forked_repo_count),
                ("affinity_privacy.label_owned", sum.owned_repo_count),
            ];
            let local_tags = [
                ("affinity_privacy.label_favorites", sum.favorites_count),
                ("affinity_privacy.label_watched", sum.watched_count),
                ("affinity_privacy.label_installed", sum.installed_count),
                ("affinity_privacy.label_viewed", sum.viewed_count),
                ("affinity_privacy.label_searches", sum.search_query_count),
            ];

            let mut tag_strip = h_flex().w_full().flex_wrap().gap(px(8.0));
            for (k, c) in github_tags {
                tag_strip = tag_strip.child(stat_pill(
                    format!("affinity-stat-{k}"),
                    t(locale, k).to_string(),
                    Some(c),
                    !github_enabled,
                ));
            }
            tag_strip = tag_strip.child(stat_pill(
                "affinity-stat-synced".to_string(),
                synced,
                None,
                !github_enabled,
            ));
            for (k, c) in local_tags {
                tag_strip = tag_strip.child(stat_pill(
                    format!("affinity-stat-{k}"),
                    t(locale, k).to_string(),
                    Some(c),
                    !local_enabled,
                ));
            }
            tag_strip = tag_strip.child(stat_pill(
                "affinity-stat-feedback".to_string(),
                t(locale, "affinity_privacy.label_feedback").to_string(),
                Some(sum.feedback_count),
                false,
            ));

            let mut top_spans: Vec<String> = Vec::new();
            let top_cats: Vec<String> = sum
                .top_categories
                .iter()
                .filter(|c| !c.category.trim().is_empty())
                .map(|c| {
                    let lbl = localized_category_label(&c.category, "", locale);
                    let pct = (c.weight * 100.0).round() as i64;
                    format!("{lbl} ({pct}%)")
                })
                .collect();
            if !top_cats.is_empty() {
                let joined = top_cats.join(" · ");
                top_spans.push(t_args(
                    locale,
                    "affinity_privacy.top_categories",
                    &[("items", joined.as_str())],
                ));
            }
            if !sum.top_languages.is_empty() {
                let joined = sum.top_languages.join(" / ");
                top_spans.push(t_args(
                    locale,
                    "affinity_privacy.top_languages",
                    &[("items", joined.as_str())],
                ));
            }
            if !sum.interest_seeds.is_empty() {
                let joined = sum
                    .interest_seeds
                    .iter()
                    .map(|c| localized_category_label(c, "", locale))
                    .collect::<Vec<_>>()
                    .join(" · ");
                top_spans.push(t_args(
                    locale,
                    "affinity_privacy.interest_seeds",
                    &[("items", joined.as_str())],
                ));
            }

            v_flex()
                .w_full()
                .pt(px(12.0))
                .border_t_1()
                .border_color(palette.border_subtle)
                .gap(px(8.0))
                .child(tag_strip)
                .when(!top_spans.is_empty(), |this| {
                    this.child(h_flex().w_full().flex_wrap().gap(px(8.0)).children(
                        top_spans.into_iter().map(|line| {
                            div()
                                .text_size(theme.typography.xs)
                                .text_color(palette.text_secondary)
                                .child(line)
                        }),
                    ))
                })
                .into_any_element()
        });

        let card_body = settings_col_row(true, 12.0, theme)
            .track_focus(&self.affinity_focus)
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .flex_wrap()
                    .gap(px(12.0))
                    .child(
                        h_flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Compass)
                                    .size(px(14.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(settings_row_label(
                                t(locale, "affinity_privacy.title"),
                                theme,
                            ))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(theme.radii.xs)
                                    .bg(palette.bg_fill_control)
                                    .border_1()
                                    .border_color(palette.border_subtle)
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(Icon::new(YeziIcon::ShieldCheck).size(px(14.0)))
                                    .child(t(locale, "affinity_privacy.local_badge").to_string()),
                            )
                            .when_some(self.notice.read(cx).feedback().cloned(), |this, entry| {
                                this.child(
                                    InlineNotice::new(entry.tone, entry.text)
                                        .variant(InlineNoticeVariant::Badge)
                                        .size(InlineNoticeSize::Xs),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(settings_fill_button(
                                "affinity-sync-btn",
                                Some(YeziIcon::RefreshCw),
                                if self.syncing {
                                    t(locale, "affinity_privacy.syncing")
                                } else {
                                    t(locale, "affinity_privacy.sync_btn")
                                },
                                busy || !github_enabled,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.handle_sync(cx);
                                }),
                            ))
                            .when(feedback_count > 0, |row| {
                                row.child(settings_fill_button(
                                    "affinity-clear-feedback",
                                    Some(YeziIcon::EyeOff),
                                    if confirming_clear {
                                        t(locale, "affinity_privacy.clear_feedback_confirm")
                                    } else {
                                        t(locale, "affinity_privacy.clear_feedback_btn")
                                    },
                                    busy,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        this.handle_clear_feedback(cx);
                                    }),
                                ))
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::Monitor)
                                    .size(px(14.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(settings_row_label(
                                t(locale, "affinity_privacy.local_source"),
                                theme,
                            )),
                    )
                    .child(
                        SegmentedControl::new(
                            "affinity-local-seg",
                            if local_enabled { "on" } else { "off" },
                            vec![
                                SegmentedOption::new(
                                    "off",
                                    t(locale, "affinity_privacy.source_off"),
                                ),
                                SegmentedOption::new("on", t(locale, "affinity_privacy.source_on")),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.toggle_setting("enable_local_affinity", *v == "on", cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .pt(px(12.0))
                    .border_t_1()
                    .border_color(palette.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        h_flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(YeziIcon::ForgeGithub)
                                    .size(px(14.0))
                                    .text_color(palette.text_primary),
                            )
                            .child(settings_row_label(
                                t(locale, "affinity_privacy.github_source"),
                                theme,
                            )),
                    )
                    .child(
                        SegmentedControl::new(
                            "affinity-github-seg",
                            if github_enabled { "on" } else { "off" },
                            vec![
                                SegmentedOption::new(
                                    "off",
                                    t(locale, "affinity_privacy.source_off"),
                                ),
                                SegmentedOption::new("on", t(locale, "affinity_privacy.source_on")),
                            ],
                            cx.listener(|this, v: &&str, _, cx| {
                                this.toggle_setting("enable_github_affinity", *v == "on", cx);
                            }),
                        )
                        .variant(SegmentedVariant::Inset),
                    ),
            )
            .child(interests_row)
            .when_some(dashboard, |this, el| this.child(el));

        settings_section(
            "settings-affinity",
            t(locale, "settings.affinity_profile"),
            self.highlighted,
            theme,
            card_body,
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
        assert_eq!(
            t(Locale::EnUs, "affinity_privacy.interests_title"),
            "Interests"
        );
        for query in ["Interests", "  Interest directions  "] {
            assert!(matches_affinity_search(query, Locale::EnUs), "{query}");
        }
        assert!(matches_affinity_search("兴趣方向", Locale::ZhCn));
        assert!(!matches_affinity_search(
            "unmatched interest term",
            Locale::EnUs
        ));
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
        use crate::test_support::wait_until;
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
        crate::test_support::use_offline_catalog_fixture(&core);
        core.social()
            .save_interest_seeds(vec!["dev".to_string(), "games".to_string()])
            .unwrap();

        let ((store, section), handle) =
            crate::window::test_window(cx, gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
                gpui_component::init(cx);
                Locale::init(cx, Locale::ZhCn);
                crate::theme::init(cx);
                YeziGlobal::init(cx, Arc::clone(&core), tokio);
                let store = AppStore::init(cx);

                let st_win = store.clone();

                let s = cx.new(|cx| AffinityPrivacySection::new(st_win, cx));

                ((store, s.clone()), Root::new(s, window, cx))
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

        wait_until(cx, |cx| {
            section.read(cx).current_interest_list() == vec!["dev", "games"]
        });
        cx.read(|cx| {
            let s = section.read(cx);
            assert_eq!(s.current_interest_list(), vec!["dev", "games"]);
            assert!(!s.interests.editing);
        });

        // 1. 打开编辑区：预填既有方向且未修改时 dirty == false
        section.update(&mut vcx, |s, cx| {
            s.open_interests_editor(cx);
            assert!(s.interests.editing);
            assert!(!s.is_interests_dirty());
            assert!(s.interests.draft.contains("dev"));
            assert!(s.interests.draft.contains("games"));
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
            assert!(!s.interests.editing);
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
            expected_save = ordered_categories(&s.interests.draft);
            assert_eq!(expected_save, vec!["media", "dev"]);
            s.save_interests(expected_save.clone(), cx);
        });
        wait_until(cx, |cx| {
            let section = section.read(cx);
            !section.interests.saving && section.current_interest_list() == vec!["media", "dev"]
        });

        assert_eq!(
            core.social()
                .get_affinity_profile_summary()
                .unwrap()
                .interest_seeds,
            vec!["dev", "media"]
        );
        cx.read(|cx| {
            let s = section.read(cx);
            assert!(!s.interests.editing);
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
        wait_until(cx, |cx| {
            let section = section.read(cx);
            !section.interests.saving && section.current_interest_list().is_empty()
        });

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
