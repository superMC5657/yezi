#[cfg(test)]
mod tests;

use super::*;
use crate::app_runtime::spawn_core_with;
use crate::views::settings::settings_input_box_ext;
use gpui_component::input::Input;
use std::collections::HashSet;
use std::future::Future;
use yezi_core::models::SyncCatalogResult;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CatalogAction {
    Sync,
    Save,
    Confirm,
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
    rows: Vec<SourceRow>,
    confirmation: Option<Vec<String>>,
    pub(super) syncing: bool,
}

impl CatalogEditor {
    pub(super) fn new(
        saved: Option<Vec<String>>,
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
            rows,
            confirmation: None,
            syncing: false,
        }
    }

    fn draft(&self, cx: &gpui::App) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| row.input.read(cx).value().trim().to_owned())
            .collect()
    }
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
        if self.catalog.saved != library.settings.catalog_source_urls {
            self.catalog =
                CatalogEditor::new(library.settings.catalog_source_urls.clone(), window, cx);
            self.catalog_edited(cx);
        }
        if self.catalog.syncing != syncing {
            self.catalog.syncing = syncing;
            cx.notify();
        }
    }

    fn cancel_catalog_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.catalog.syncing {
            self.catalog = CatalogEditor::new(self.catalog.saved.clone(), window, cx);
            self.catalog_edited(cx);
        }
    }

    fn persist_catalog_draft(
        &mut self,
        action: CatalogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let draft = self.catalog.draft(cx);
        if self
            .catalog
            .saved
            .as_ref()
            .is_none_or(|saved| *saved == draft)
            || invalid_sources(&draft).is_some()
        {
            return false;
        }
        let confirmed = self.catalog.confirmation.take();
        if action == CatalogAction::Confirm && confirmed.as_ref() != Some(&draft) {
            cx.notify();
            return false;
        }
        self.catalog_notice.update(cx, |n, cx| n.clear(cx));
        if action == CatalogAction::Save
            && self
                .catalog
                .rows
                .iter()
                .zip(&draft)
                .any(|(row, url)| row.original != *url)
        {
            self.catalog.confirmation = Some(draft);
            cx.notify();
            return false;
        }
        let value = serde_json::json!(draft).to_string();
        let result = self.app_store.update(cx, |store, cx| {
            store.save_setting("catalog_source_urls", &value, None, cx)
        });
        if result.is_err() {
            let msg = t(Locale::current(cx), "settings.catalog_save_failed");
            self.catalog_notice
                .update(cx, |n, cx| n.show(msg, NoticeTone::Error, cx));
            cx.notify();
            return false;
        }
        let sources = self
            .app_store
            .read(cx)
            .library
            .settings
            .catalog_source_urls
            .clone();
        self.catalog = CatalogEditor::new(sources, window, cx);
        true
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
        window: &mut Window,
        cx: &mut Context<Self>,
        sync: impl Future<Output = yezi_core::AppResult<SyncCatalogResult>> + Send + 'static,
    ) {
        let saved = action != CatalogAction::Sync;
        if self.app_store.read(cx).library.catalog_syncing
            || (saved && !self.persist_catalog_draft(action, window, cx))
        {
            return;
        }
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
        let sources = self.catalog.saved.clone();
        spawn_core_with(
            cx,
            self.app_store.downgrade(),
            sync,
            move |store, result, cx| {
                store.library.catalog_syncing = false;
                store.trigger_app_event(AppEvent::CatalogSynced, cx);
                store.trigger_app_event(AppEvent::custom_apps_changed(None), cx);
                let _ = section.update(cx, |this, cx| {
                    this.catalog.syncing = false;
                    if this.catalog.saved == sources {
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
            return InlineNotice::new(NoticeTone::Error, t(locale, "settings.catalog_load_failed"))
                .into_any_element();
        };
        let draft = self.catalog.draft(cx);
        let dirty = draft != *saved;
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
                        busy || !dirty,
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
    let (key, tone) = if report.failed_sources > 0 {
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
    (msg, tone)
}
