//! 应用合集构建与分享弹窗（`CollectionShareModal`，对标 `main:src/components/CollectionShareModal.tsx`）。

use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, CountBadge, EmptyState, FeedbackState, InlineNotice,
    InlineNoticeSize,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::ModalShell;
use crate::stores::AppStore;
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::collection_share::{
    build_collection_markdown, encode_collection_deeplink, COLLECTION_DEFAULT_PRESELECT,
    COLLECTION_WARN_DEEPLINK_LEN,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, AppContext as _, ClipboardItem, Context,
    Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::BTreeSet;
use yezi_core::deeplink::{
    MAX_COLLECTION_APPS, MAX_COLLECTION_NOTE_CHARS, MAX_COLLECTION_TITLE_CHARS, MAX_DEEPLINK_LEN,
};
use yezi_core::forge::{canonical_app_id, canonical_lookup_id};
use yezi_core::models::{AppCore, AppSummary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopiedCollectionKind {
    DeepLink,
    Markdown,
}

#[derive(Debug, Clone)]
struct CandidateItem {
    key: String,
    app: AppSummary,
}

/// 搜索全目录时追加到候选列表的最大条数（种子/收藏候选不计入）。
const CATALOG_SEARCH_LIMIT: usize = 50;

pub struct CollectionShareModal {
    app_store: Entity<AppStore>,
    candidates: Vec<CandidateItem>,
    /// 全目录（含本地库）候选，仅在输入搜索词时参与筛选，支持勾选收藏以外的应用。
    catalog_pool: Vec<CandidateItem>,
    selected_ids: BTreeSet<String>,
    title_input: Entity<InputState>,
    note_input: Entity<InputState>,
    search_input: Entity<InputState>,
    title_text: String,
    note_text: String,
    search_query: String,
    copied_kind: Option<CopiedCollectionKind>,
    feedback: Entity<FeedbackState>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for CollectionShareModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn build_candidate_pool(store: &AppStore, seed_ids: &[String]) -> Vec<CandidateItem> {
    let mut by_id: std::collections::HashMap<String, AppSummary> = std::collections::HashMap::new();
    for app in store.full_merged_catalog_apps() {
        by_id.insert(canonical_lookup_id(&app.core.id), app.clone());
    }

    let source_ids: Vec<String> = if seed_ids.is_empty() {
        store
            .favorites_view_apps()
            .into_iter()
            .map(|a| a.core.id)
            .collect()
    } else {
        seed_ids.to_vec()
    };

    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for raw in source_ids {
        let Some(canon) = canonical_app_id(&raw) else {
            continue;
        };
        if !seen.insert(canon.clone()) {
            continue;
        }
        let app = by_id
            .get(&canonical_lookup_id(&canon))
            .cloned()
            .map(|mut a| {
                a.core.id = canon.clone();
                a
            })
            .unwrap_or_else(|| {
                let (owner, repo) = canon.split_once('/').unwrap_or(("", canon.as_str()));
                AppSummary {
                    core: AppCore {
                        id: canon.clone(),
                        name: if repo.is_empty() {
                            canon.clone()
                        } else {
                            repo.to_string()
                        },
                        description_en: None,
                        owner: owner.to_string(),
                        repo: repo.to_string(),
                        icon: String::new(),
                        icon_bg: String::new(),
                        description: String::new(),
                        stars: 0,
                        forks: 0,
                        license: String::new(),
                        latest_version: String::new(),
                        category: String::new(),
                        category_name: String::new(),
                        is_verified: false,
                        forge: None,
                        forge_host: None,
                        homepage: None,
                        platforms: Vec::new(),
                        is_cataloged: Some(true),
                        source: None,
                        status: None,
                        added_at: None,
                        alternatives: Vec::new(),
                    },
                }
            });
        list.push(CandidateItem { key: canon, app });
    }
    list
}

fn build_catalog_pool(store: &AppStore, seeded: &[CandidateItem]) -> Vec<CandidateItem> {
    let mut seen: BTreeSet<String> = seeded.iter().map(|c| c.key.clone()).collect();
    let mut list = Vec::new();
    for app in store.full_merged_catalog_apps() {
        let Some(canon) = canonical_app_id(&app.core.id) else {
            continue;
        };
        if !seen.insert(canon.clone()) {
            continue;
        }
        let mut app = app.clone();
        app.core.id = canon.clone();
        list.push(CandidateItem { key: canon, app });
    }
    list
}

fn candidate_matches(c: &CandidateItem, q: &str) -> bool {
    c.key.to_lowercase().contains(q)
        || c.app.core.name.to_lowercase().contains(q)
        || c.app.core.description.to_lowercase().contains(q)
}

impl CollectionShareModal {
    pub fn new(
        app_store: Entity<AppStore>,
        app_ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = Locale::current(cx);
        let default_title = t(locale, "collection.share.default_favorites_title").to_string();
        let candidates = build_candidate_pool(app_store.read(cx), &app_ids);
        let catalog_pool = build_catalog_pool(app_store.read(cx), &candidates);
        let selected_ids: BTreeSet<String> = candidates
            .iter()
            .take(COLLECTION_DEFAULT_PRESELECT)
            .map(|c| c.key.clone())
            .collect();

        let title_init = default_title.clone();
        let title_input = cx.new(|cx| {
            let mut st = InputState::new(window, cx)
                .placeholder(t(locale, "collection.share.title_placeholder"));
            st.set_value(title_init, window, cx);
            st
        });
        let note_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, "collection.share.note_placeholder"))
        });
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t(locale, "collection.share.search_placeholder"))
        });
        let feedback = cx.new(|_| FeedbackState::new());

        let sub_title = cx.subscribe_in(
            &title_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.title_text = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_note = cx.subscribe_in(
            &note_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.note_text = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_search = cx.subscribe_in(
            &search_input,
            window,
            |this, state, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.search_query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let sub_fb = cx.observe(&feedback, |_, _, cx| cx.notify());
        let mut subs = vec![sub_title, sub_note, sub_search, sub_fb];
        if let Some(icon_store) = app_store.read(cx).icon_store() {
            subs.push(cx.observe(&icon_store, |_, _, cx| cx.notify()));
        }

        Self {
            app_store,
            candidates,
            catalog_pool,
            selected_ids,
            title_input,
            note_input,
            search_input,
            title_text: default_title,
            note_text: String::new(),
            search_query: String::new(),
            copied_kind: None,
            feedback,
            focus_handle: cx.focus_handle(),
            _subscriptions: subs,
        }
    }

    pub fn toggle_app(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.selected_ids.contains(key) {
            self.selected_ids.remove(key);
        } else if self.selected_ids.len() < MAX_COLLECTION_APPS {
            self.selected_ids.insert(key.to_string());
        }
        cx.notify();
    }

    pub fn select_top(&mut self, cx: &mut Context<Self>) {
        let filtered = self.filtered_candidates();
        let mut next = BTreeSet::new();
        for item in filtered {
            next.insert(item.key.clone());
            if next.len() >= MAX_COLLECTION_APPS {
                break;
            }
        }
        self.selected_ids = next;
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected_ids.clear();
        cx.notify();
    }

    /// 无搜索词时列出种子/收藏候选；有搜索词时先匹配候选，再追加全目录命中（上限 `CATALOG_SEARCH_LIMIT`）。
    /// 已勾选的全目录条目始终保留在列表中，便于取消勾选。
    fn filtered_candidates(&self) -> Vec<&CandidateItem> {
        let q = self.search_query.trim().to_lowercase();
        if q.is_empty() {
            return self
                .candidates
                .iter()
                .chain(
                    self.catalog_pool
                        .iter()
                        .filter(|c| self.selected_ids.contains(&c.key)),
                )
                .collect();
        }
        self.candidates
            .iter()
            .filter(|c| candidate_matches(c, &q))
            .chain(
                self.catalog_pool
                    .iter()
                    .filter(|c| candidate_matches(c, &q))
                    .take(CATALOG_SEARCH_LIMIT),
            )
            .collect()
    }

    fn selected_apps(&self) -> Vec<AppSummary> {
        self.candidates
            .iter()
            .chain(self.catalog_pool.iter())
            .filter(|c| self.selected_ids.contains(&c.key))
            .map(|c| c.app.clone())
            .collect()
    }

    pub fn copy_artifact(
        &mut self,
        kind: CopiedCollectionKind,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if value.is_empty() {
            return;
        }
        let locale = Locale::current(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(value.to_string()));
        self.copied_kind = Some(kind);
        let key = match kind {
            CopiedCollectionKind::DeepLink => "collection.share.copied_deeplink",
            CopiedCollectionKind::Markdown => "collection.share.copied_markdown",
        };
        self.feedback
            .update(cx, |f, cx| f.show_success(t(locale, key), cx));
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}

impl Render for CollectionShareModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = Locale::current(cx);
        let icon_store = self.app_store.read(cx).icon_store();
        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;

        let selected_apps = self.selected_apps();
        let selected_ids_vec: Vec<&str> =
            selected_apps.iter().map(|a| a.core.id.as_str()).collect();
        let deep_link = encode_collection_deeplink(
            &self.title_text,
            Some(self.note_text.as_str()),
            selected_ids_vec,
        );
        let markdown = build_collection_markdown(
            &self.title_text,
            &self.note_text,
            &selected_apps,
            if deep_link.exceeds_max_len {
                ""
            } else {
                &deep_link.url
            },
            locale,
            t(locale, "collection.share.markdown_heading_fallback"),
        );

        let title_chars = self.title_text.chars().count();
        let note_chars = self.note_text.chars().count();
        let near_limit = deep_link.length >= COLLECTION_WARN_DEEPLINK_LEN;
        let limit_reached = self.selected_ids.len() >= MAX_COLLECTION_APPS;

        let max_s = MAX_COLLECTION_APPS.to_string();
        let len_s = deep_link.length.to_string();
        let max_len_s = MAX_DEEPLINK_LEN.to_string();

        let header = h_flex()
            .w_full()
            .px(px(24.0))
            .pt(px(18.0))
            .pb(px(14.0))
            .border_b_1()
            .border_color(palette.border_subtle)
            .bg(palette.bg_panel)
            .items_start()
            .justify_between()
            .gap(px(12.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(theme.typography.lg)
                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(t(locale, "collection.share.title")),
                    )
                    .child(
                        div()
                            .text_size(theme.typography.sm)
                            .text_color(palette.text_secondary)
                            .child(t(locale, "collection.share.subtitle")),
                    ),
            )
            .child(
                Button::new("collection-share-close")
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(YeziIcon::X).size(px(14.0)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close(cx);
                    })),
            )
            .into_any_element();

        let filtered = self.filtered_candidates();
        let candidate_rows: Vec<AnyElement> =
            if filtered.is_empty() && self.search_query.trim().is_empty() {
                vec![EmptyState::new()
                    .icon(YeziIcon::Inbox)
                    .title(t(locale, "collection.share.empty_candidates"))
                    .into_any_element()]
            } else if filtered.is_empty() {
                vec![EmptyState::new()
                    .icon(YeziIcon::Search)
                    .title(t(locale, "collection.share.empty_search"))
                    .into_any_element()]
            } else {
                filtered
                    .into_iter()
                    .enumerate()
                    .map(|(ix, item)| {
                        let is_sel = self.selected_ids.contains(&item.key);
                        let disabled = !is_sel && limit_reached;
                        let key_toggle = item.key.clone();
                        h_flex()
                            .id(("collection-cand", ix))
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .gap(px(10.0))
                            .items_center()
                            .rounded(theme.radii.sm)
                            .border_1()
                            .border_color(if is_sel {
                                palette.brand_primary
                            } else {
                                palette.border_subtle
                            })
                            .bg(if is_sel {
                                palette.brand_subtle
                            } else {
                                palette.bg_card
                            })
                            .when(disabled, |r| r.opacity(0.5))
                            .when(!disabled, |r| {
                                r.cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_app(&key_toggle, cx);
                                    }))
                            })
                            .child(
                                Icon::new(if is_sel {
                                    YeziIcon::CheckCircle2
                                } else {
                                    YeziIcon::Plus
                                })
                                .size(px(14.0))
                                .text_color(if is_sel {
                                    palette.brand_primary
                                } else {
                                    palette.text_tertiary
                                }),
                            )
                            .child({
                                let frame = AppIconFrame::new(item.app.core.name.clone())
                                    .app_id(item.key.clone())
                                    .icon_bg(item.app.core.icon_bg.clone())
                                    .remote_url_hint(item.app.core.icon.clone())
                                    .size(AppIconFrameSize::Sm);
                                match icon_store.clone() {
                                    Some(store) => frame.icon_store(store),
                                    None => frame,
                                }
                            })
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(theme.typography.sm)
                                            .font_weight(FONT_WEIGHT_MEDIUM)
                                            .text_color(palette.text_primary)
                                            .truncate()
                                            .child(item.app.core.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_family(theme.mono_font_family.clone())
                                            .text_size(theme.typography.xs)
                                            .text_color(palette.text_tertiary)
                                            .truncate()
                                            .child(item.key.clone()),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect()
            };

        let body = v_flex()
            .w_full()
            .p(px(20.0))
            .gap(px(14.0))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "collection.share.title_label")),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(if title_chars > MAX_COLLECTION_TITLE_CHARS {
                                        palette.status_warning
                                    } else {
                                        palette.text_tertiary
                                    })
                                    .child(format!("{title_chars}/{MAX_COLLECTION_TITLE_CHARS}")),
                            ),
                    )
                    .child(Input::new(&self.title_input).small()),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(6.0))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_MEDIUM)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "collection.share.note_label")),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(if note_chars > MAX_COLLECTION_NOTE_CHARS {
                                        palette.status_warning
                                    } else {
                                        palette.text_tertiary
                                    })
                                    .child(format!("{note_chars}/{MAX_COLLECTION_NOTE_CHARS}")),
                            ),
                    )
                    .child(Input::new(&self.note_input).small()),
            )
            .child(
                v_flex()
                    .w_full()
                    .gap(px(8.0))
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(theme.typography.sm)
                                            .font_weight(FONT_WEIGHT_SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(t(locale, "collection.share.apps_label")),
                                    )
                                    .child(CountBadge::new(self.selected_ids.len())),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("col-select-top")
                                            .secondary()
                                            .xsmall()
                                            .label(SharedString::from(t_args(
                                                locale,
                                                "collection.share.select_top",
                                                &[("max", max_s.as_str())],
                                            )))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.select_top(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("col-clear-sel")
                                            .ghost()
                                            .xsmall()
                                            .label(SharedString::from(t(
                                                locale,
                                                "collection.share.clear",
                                            )))
                                            .disabled(self.selected_ids.is_empty())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.clear_selection(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(Input::new(&self.search_input).small())
                    .when(limit_reached, |col| {
                        col.child(
                            InlineNotice::new(
                                NoticeTone::Warning,
                                t_args(
                                    locale,
                                    "collection.share.limit_reached",
                                    &[("max", max_s.as_str())],
                                ),
                            )
                            .size(InlineNoticeSize::Xs),
                        )
                    })
                    .child(v_flex().w_full().gap(px(6.0)).children(candidate_rows)),
            )
            .child(
                v_flex()
                    .w_full()
                    .p(px(12.0))
                    .gap(px(6.0))
                    .rounded(theme.radii.md)
                    .border_1()
                    .border_color(if deep_link.exceeds_max_len {
                        palette.status_danger
                    } else {
                        palette.border_subtle
                    })
                    .bg(palette.bg_card)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .font_weight(FONT_WEIGHT_SEMIBOLD)
                                    .text_color(palette.text_secondary)
                                    .child(t(locale, "collection.share.deeplink_label")),
                            )
                            .child(
                                div()
                                    .text_size(theme.typography.xs)
                                    .text_color(if deep_link.exceeds_max_len {
                                        palette.status_danger
                                    } else if near_limit {
                                        palette.status_warning
                                    } else {
                                        palette.text_tertiary
                                    })
                                    .child(t_args(
                                        locale,
                                        "collection.share.length_counter",
                                        &[("length", len_s.as_str()), ("max", max_len_s.as_str())],
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .p(px(8.0))
                            .rounded(theme.radii.sm)
                            .bg(palette.bg_input)
                            .font_family(theme.mono_font_family.clone())
                            .text_size(theme.typography.xs)
                            .text_color(palette.text_primary)
                            .child(if deep_link.url.is_empty() {
                                "yezi://collection?...".to_string()
                            } else {
                                deep_link.url.clone()
                            }),
                    )
                    .when(deep_link.exceeds_max_len, |col| {
                        col.child(
                            InlineNotice::new(
                                NoticeTone::Error,
                                t(locale, "collection.share.length_exceeded"),
                            )
                            .size(InlineNoticeSize::Xs),
                        )
                    })
                    .when(!deep_link.exceeds_max_len && near_limit, |col| {
                        col.child(
                            InlineNotice::new(
                                NoticeTone::Warning,
                                t(locale, "collection.share.length_near_limit"),
                            )
                            .size(InlineNoticeSize::Xs),
                        )
                    }),
            )
            .into_any_element();

        let fb_entry = self.feedback.read(cx).feedback().cloned();
        let md_val = markdown.clone();
        let dl_val = deep_link.url.clone();

        let footer = h_flex()
            .w_full()
            .px(px(24.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(palette.border_subtle)
            .bg(palette.card_bg_subtle)
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().flex_1().min_w_0().when_some(fb_entry, |slot, fb| {
                slot.child(InlineNotice::new(fb.tone, fb.text).size(InlineNoticeSize::Xs))
            }))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("col-copy-markdown-btn")
                            .secondary()
                            .small()
                            .icon(
                                Icon::new(
                                    if self.copied_kind == Some(CopiedCollectionKind::Markdown) {
                                        YeziIcon::Check
                                    } else {
                                        YeziIcon::Copy
                                    },
                                )
                                .size(px(13.0)),
                            )
                            .label(SharedString::from(t(
                                locale,
                                "collection.share.copy_markdown",
                            )))
                            .disabled(selected_apps.is_empty())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_artifact(CopiedCollectionKind::Markdown, &md_val, cx);
                            })),
                    )
                    .child(
                        Button::new("col-copy-deeplink-btn")
                            .primary()
                            .small()
                            .icon(
                                Icon::new(
                                    if self.copied_kind == Some(CopiedCollectionKind::DeepLink) {
                                        YeziIcon::Check
                                    } else {
                                        YeziIcon::Link2
                                    },
                                )
                                .size(px(13.0)),
                            )
                            .label(SharedString::from(t(
                                locale,
                                "collection.share.copy_deeplink",
                            )))
                            .disabled(selected_apps.is_empty() || deep_link.exceeds_max_len)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_artifact(CopiedCollectionKind::DeepLink, &dl_val, cx);
                            })),
                    ),
            )
            .into_any_element();

        ModalShell::new("yezi-collection-share-modal")
            .focus_handle(self.focus_handle.clone())
            .max_width(px(680.0))
            .max_height(Some(px(720.0)))
            .padding(px(0.0))
            .custom_header(header)
            .body(body)
            .footer(footer)
    }
}
