#[cfg(test)]
mod tests;

use super::*;
use crate::app_runtime::spawn_core_with;
use crate::views::settings::settings_input_box_ext;
use gpui_component::input::Input;
use std::collections::HashSet;
use std::future::Future;
use yezi_core::models::{CatalogSourceFailureReason, SyncCatalogResult};

type CatalogDraftReceipt = (
    tokio::sync::oneshot::Receiver<Result<(), String>>,
    Vec<String>,
);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogAction {
    Sync,
    Save,
    Confirm,
    Recover,
}

struct SourceRow {
    input: Entity<InputState>,
    original: String,
    _changes: Subscription,
}

impl SourceRow {
    fn new(value: &str, window: &mut Window, cx: &mut Context<NetworkAccountSection>) -> Self {
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("https://.../catalog.json");
            state.set_value(value.to_owned(), window, cx);
            state
        });
        let changes = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.catalog_edited(cx);
            }
        });
        Self {
            input,
            original: value.to_owned(),
            _changes: changes,
        }
    }
}

pub(super) struct CatalogEditor {
    saved: Option<Vec<String>>,
    corrupt: bool,
    rows: Vec<SourceRow>,
    confirmation: Option<Vec<String>>,
    pub(super) syncing: bool,
}

impl CatalogEditor {
    pub(super) fn new(
        saved: Option<Vec<String>>,
        corrupt: bool,
        window: &mut Window,
        cx: &mut Context<NetworkAccountSection>,
    ) -> Self {
        let rows = saved
            .iter()
            .flatten()
            .map(|url| SourceRow::new(url, window, cx))
            .collect();
        Self {
            saved,
            corrupt,
            rows,
            confirmation: None,
            syncing: false,
        }
    }

    fn draft(&self, cx: &gpui::App) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| normalize_source(&row.input.read(cx).value()))
            .collect()
    }

    fn can_cancel(&self, saved: &[String], cx: &gpui::App) -> bool {
        self.rows.len() != saved.len()
            || self
                .rows
                .iter()
                .zip(saved)
                .any(|(row, value)| row.input.read(cx).value().as_ref() != value.as_str())
    }
}

fn normalize_source(value: &str) -> String {
    let mut value = value.trim().to_owned();
    if let Some((scheme, _)) = value.split_once("://") {
        let end = scheme.len();
        if ["http", "https", "file"]
            .iter()
            .any(|s| scheme.eq_ignore_ascii_case(s))
        {
            value[..end].make_ascii_lowercase();
        }
    }
    value
}

fn invalid_sources(draft: &[String]) -> Option<&'static str> {
    if draft.iter().any(String::is_empty) {
        Some("settings.catalog_blank")
    } else if draft.iter().collect::<HashSet<_>>().len() != draft.len() {
        Some("settings.catalog_duplicate")
    } else {
        None
    }
}

impl NetworkAccountSection {
    fn catalog_edited(&mut self, cx: &mut Context<Self>) {
        self.catalog.confirmation = None;
        self.catalog_notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();
    }

    fn add_catalog_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.catalog.syncing {
            return;
        }
        let row = SourceRow::new("", window, cx);
        window.focus(&row.input.read(cx).focus_handle(cx), cx);
        self.catalog.rows.push(row);
        self.catalog_edited(cx);
    }

    fn remove_catalog_source(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        if self.catalog.syncing {
            return;
        }
        self.catalog.rows.retain(|row| row.input != *input);
        self.catalog_edited(cx);
    }

    pub(super) fn update_catalog_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let library = &self.app_store.read(cx).library;
        let syncing = library.catalog_syncing;
        if self.catalog.saved != library.settings.catalog_source_urls
            || self.catalog.corrupt != library.settings.catalog_sources_invalid
        {
            self.catalog = CatalogEditor::new(
                library.settings.catalog_source_urls.clone(),
                library.settings.catalog_sources_invalid,
                window,
                cx,
            );
            self.catalog_edited(cx);
        }
        if self.catalog.syncing != syncing {
            self.catalog.syncing = syncing;
            cx.notify();
        }
    }

    fn cancel_catalog_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.catalog.syncing && self.catalog.saved.is_some() {
            self.catalog = CatalogEditor::new(self.catalog.saved.clone(), false, window, cx);
            self.catalog_edited(cx);
        }
    }

    fn persist_catalog_draft(
        &mut self,
        action: CatalogAction,
        cx: &mut Context<Self>,
    ) -> Option<CatalogDraftReceipt> {
        let draft = if action == CatalogAction::Recover {
            let settings = &self.app_store.read(cx).library.settings;
            if !settings.catalog_sources_invalid || settings.catalog_source_urls.is_some() {
                return None;
            }
            Vec::new()
        } else {
            let draft = self.catalog.draft(cx);
            if self
                .catalog
                .saved
                .as_ref()
                .is_none_or(|saved| *saved == draft)
                || invalid_sources(&draft).is_some()
            {
                return None;
            }
            let confirmed = self.catalog.confirmation.take();
            if action == CatalogAction::Confirm && confirmed.as_ref() != Some(&draft) {
                cx.notify();
                return None;
            }
            if action == CatalogAction::Save
                && self
                    .catalog
                    .rows
                    .iter()
                    .zip(&draft)
                    .any(|(row, url)| row.original != *url)
            {
                self.catalog_notice.update(cx, |n, cx| n.clear(cx));
                self.catalog.confirmation = Some(draft);
                cx.notify();
                return None;
            }
            draft
        };

        self.catalog_notice.update(cx, |n, cx| n.clear(cx));
        let value = serde_json::json!(draft).to_string();
        let result = self.app_store.update(cx, |store, cx| {
            store.save_setting_with_ack("catalog_source_urls", &value, None, cx)
        });
        if result.is_err() {
            let msg = t(Locale::current(cx), "settings.catalog_save_failed");
            self.catalog_notice
                .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
            cx.notify();
            return None;
        }
        result.ok().map(|receipt| (receipt, draft))
    }

    pub(super) fn handle_catalog_action(
        &mut self,
        action: CatalogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.run_catalog_action(action, window, cx, async move {
            core.catalog().sync_catalog(true).await
        });
    }

    fn run_catalog_action(
        &mut self,
        action: CatalogAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
        sync: impl Future<Output = yezi_core::AppResult<SyncCatalogResult>> + Send + 'static,
    ) {
        let saved = action != CatalogAction::Sync;
        if self.app_store.read(cx).library.catalog_syncing {
            return;
        }
        let write = if saved {
            let Some((receipt, draft)) = self.persist_catalog_draft(action, cx) else {
                return;
            };
            Some((receipt, draft))
        } else {
            None
        };
        self.catalog.confirmation = None;
        self.catalog.syncing = true;
        self.app_store.update(cx, |store, cx| {
            store.library.catalog_syncing = true;
            cx.notify();
        });
        self.catalog_notice.update(cx, |n, cx| n.clear(cx));
        cx.notify();

        // 即使用户切走设置页或拉取失败，也要刷新已移除源的条目。
        let section = cx.weak_entity();
        let sources = write
            .as_ref()
            .map(|(_, draft)| draft.clone())
            .or_else(|| self.catalog.saved.clone());
        let corrupt = !saved && self.catalog.corrupt;
        spawn_core_with(
            cx,
            self.app_store.downgrade(),
            async move {
                if let Some((receipt, _)) = write {
                    if !matches!(receipt.await, Ok(Ok(()))) {
                        return None;
                    }
                }
                Some(sync.await)
            },
            move |store, result, cx| {
                store.library.catalog_syncing = false;
                let Some(result) = result else {
                    let _ = section.update(cx, |this, cx| {
                        this.catalog.syncing = false;
                        let msg = t(Locale::current(cx), "settings.catalog_save_failed");
                        this.catalog_notice
                            .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
                        cx.notify();
                    });
                    cx.notify();
                    return;
                };
                store.trigger_app_event(AppEvent::CatalogSynced, cx);
                store.trigger_app_event(AppEvent::custom_apps_changed(None), cx);
                let settings = &store.library.settings;
                let current = settings.catalog_source_urls == sources
                    && settings.catalog_sources_invalid == corrupt;
                let _ = section.update(cx, |this, cx| {
                    this.catalog.syncing = false;
                    if current {
                        let (msg, tone) = sync_notice(Locale::current(cx), saved, result);
                        this.catalog_notice
                            .update(cx, |n, cx| n.show(msg, tone, cx));
                    }
                    cx.notify();
                });
            },
        )
        .detach();
    }

    pub(super) fn render_catalog_editor(
        &self,
        locale: Locale,
        theme: &YeziTheme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let busy = self.catalog.syncing;
        let Some(saved) = &self.catalog.saved else {
            if self.catalog.corrupt {
                return v_flex()
                    .w_full()
                    .gap(px(8.0))
                    .items_start()
                    .child(InlineNotice::new(
                        NoticeTone::Error,
                        t(locale, "settings.catalog_corrupt"),
                    ))
                    .child(settings_fill_button(
                        "settings-recover-catalog-sources",
                        None,
                        t(locale, "settings.catalog_recover"),
                        busy,
                        theme,
                        cx.listener(|this, _, window, cx| {
                            this.handle_catalog_action(CatalogAction::Recover, window, cx)
                        }),
                    ))
                    .into_any_element();
            }
            return InlineNotice::new(NoticeTone::Error, t(locale, "settings.catalog_load_failed"))
                .into_any_element();
        };
        let draft = self.catalog.draft(cx);
        let dirty = draft != *saved;
        let can_cancel = dirty || self.catalog.can_cancel(saved, cx);
        let invalid = invalid_sources(&draft);
        let confirming = self.catalog.confirmation.is_some();
        let action = if confirming {
            CatalogAction::Confirm
        } else {
            CatalogAction::Save
        };
        v_flex()
            .w_full()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(theme.typography.sm)
                    .text_color(theme.palette.text_secondary)
                    .child(t(
                        locale,
                        if self.catalog.rows.is_empty() {
                            "settings.catalog_empty"
                        } else {
                            "settings.catalog_extra_sources"
                        },
                    )),
            )
            .children(self.catalog.rows.iter().enumerate().map(|(index, row)| {
                let input = row.input.clone();
                let label = t_args(
                    locale,
                    "settings.catalog_address",
                    &[("index", &(index + 1).to_string())],
                );
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(8.0))
                    .child(settings_input_box_ext(
                        Input::new(&input).disabled(busy).aria_label(label),
                        theme,
                    ))
                    .child(settings_fill_button(
                        ("settings-remove-source", index),
                        Some(YeziIcon::Trash2),
                        t(locale, "settings.catalog_remove"),
                        busy,
                        theme,
                        cx.listener(move |this, _, _, cx| this.remove_catalog_source(&input, cx)),
                    ))
            }))
            .when_some(invalid, |el, key| {
                el.child(InlineNotice::new(NoticeTone::Error, t(locale, key)))
            })
            .when(confirming, |el| {
                el.child(InlineNotice::new(
                    NoticeTone::Warning,
                    t(locale, "settings.catalog_warn_custom"),
                ))
            })
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(px(8.0))
                    .child(settings_fill_button(
                        "settings-add-source",
                        Some(YeziIcon::Plus),
                        t(locale, "settings.catalog_add_source"),
                        busy,
                        theme,
                        cx.listener(|this, _, window, cx| this.add_catalog_source(window, cx)),
                    ))
                    .child(settings_fill_button(
                        "settings-save-catalog-source",
                        None,
                        t(
                            locale,
                            if confirming {
                                "settings.catalog_confirm_save"
                            } else {
                                "settings.catalog_save_btn"
                            },
                        ),
                        busy || !dirty || invalid.is_some(),
                        theme,
                        cx.listener(move |this, _, window, cx| {
                            this.handle_catalog_action(action, window, cx)
                        }),
                    ))
                    .child(settings_fill_button(
                        "settings-cancel-catalog-source",
                        None,
                        t(locale, "common.cancel"),
                        busy || !can_cancel,
                        theme,
                        cx.listener(|this, _, window, cx| this.cancel_catalog_edit(window, cx)),
                    )),
            )
            .into_any_element()
    }
}

fn sync_notice(
    locale: Locale,
    saved: bool,
    result: yezi_core::AppResult<SyncCatalogResult>,
) -> (String, NoticeTone) {
    let mut msg = if saved {
        t(locale, "settings.catalog_saved").to_owned()
    } else {
        String::new()
    };
    let Ok(report) = result else {
        msg.push_str(t(locale, "settings.catalog_sync_failed"));
        return (msg, NoticeTone::Error);
    };
    let (key, tone) = if report.all_failed {
        ("settings.catalog_sync_failed", NoticeTone::Error)
    } else if report.failed_sources > 0 {
        ("settings.catalog_partial", NoticeTone::Warning)
    } else {
        ("settings.catalog_synced", NoticeTone::Success)
    };
    msg.push_str(&t_args(
        locale,
        key,
        &[
            ("count", &report.count.to_string()),
            ("failed", &report.failed_sources.to_string()),
        ],
    ));
    if !report.graduated.is_empty() {
        msg.push_str(&t_args(
            locale,
            "settings.catalog_graduated",
            &[("apps", &report.graduated.join(", "))],
        ));
    }
    for (position, failure) in report.failures.iter().enumerate() {
        if position > 0 {
            msg.push(';');
        }
        let source = if failure.index == 0 {
            t(locale, "settings.catalog_failure_primary").to_owned()
        } else {
            t_args(
                locale,
                "settings.catalog_failure_row",
                &[("index", &failure.index.to_string())],
            )
        };
        let reason = match &failure.reason {
            CatalogSourceFailureReason::Address => t(locale, "settings.catalog_failure_address"),
            CatalogSourceFailureReason::Manifest => t(locale, "settings.catalog_failure_manifest"),
            CatalogSourceFailureReason::License => t(locale, "settings.catalog_failure_license"),
        };
        msg.push_str(&format!(" {source}: {reason}"));
    }
    (msg, tone)
}
