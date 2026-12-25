//! 存量应用导入弹窗（`AppImportModal`，见 ADR-0028 / ADR-0033）。

use crate::app_runtime::{spawn_core, YeziGlobal};
use crate::assets::YeziIcon;
use crate::components::{
    AppIconFrame, AppIconFrameSize, CountBadge, EmptyState, FlyoutMenu, FlyoutMenuItem,
    InlineNotice, InlineNoticeSize, StatusBanner, StatusTag,
};
use crate::i18n::{t, t_args, Locale};
use crate::modals::{ModalShell, ModalSize};
use crate::stores::{AppEvent, AppStore, ViewType};
use crate::theme::{NoticeTone, YeziTheme, FONT_WEIGHT_MEDIUM, FONT_WEIGHT_SEMIBOLD};
use crate::utils::app_helper::strip_version_prefix;
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, App, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{h_flex, v_flex, Disableable as _, Icon, Sizable as _};
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use yezi_core::scanner::{
    scan_dirs::CustomScanDirEntry, types::TIER_HIGH_CONFIDENCE_THRESHOLD, AppMatchResult,
    ConfidenceTier, ImportAppRequest, MatchReason, MatchedSourceCandidate, SourceKind,
};

mod model;
mod view;

#[cfg(test)]
mod tests;

pub use model::*;

pub struct AppImportModal {
    app_store: Entity<AppStore>,
    scan_seq: u64,
    is_loading: bool,
    matches: Vec<AppMatchResult>,
    unavailable: Vec<yezi_core::services::UnavailableLink>,
    confirming_link: Option<String>,
    selected_ids: BTreeSet<String>,
    selected_source_by_id: HashMap<String, usize>,
    custom_dirs: Vec<CustomScanDirEntry>,
    paths_revision: u64,
    is_scope_expanded: bool,
    path_error: Option<String>,
    is_saving_paths: bool,
    is_importing: bool,
    error: Option<String>,
    focus_handle: FocusHandle,
}

impl Focusable for AppImportModal {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppImportModal {
    pub fn new(app_store: Entity<AppStore>, cx: &mut Context<Self>) -> Self {
        let mut modal = Self {
            app_store,
            scan_seq: 0,
            is_loading: false,
            matches: Vec::new(),
            unavailable: Vec::new(),
            confirming_link: None,
            selected_ids: BTreeSet::new(),
            selected_source_by_id: HashMap::new(),
            custom_dirs: Vec::new(),
            paths_revision: 0,
            is_scope_expanded: false,
            path_error: None,
            is_saving_paths: false,
            is_importing: false,
            error: None,
            focus_handle: cx.focus_handle(),
        };
        modal.reload_custom_dirs(cx);
        modal.run_scan(cx);
        modal
    }

    pub fn is_importing(&self) -> bool {
        self.is_importing
    }

    pub fn reload_custom_dirs(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.is_saving_paths = true;
        self.paths_revision = self.paths_revision.wrapping_add(1);
        let revision = self.paths_revision;
        let core = Arc::clone(&global.core);
        let scanner = core.scanner();
        spawn_core(
            cx,
            async move { core.blocking(move || scanner.list_custom_scan_dirs()).await },
            move |modal, result, cx| {
                if modal.paths_revision == revision {
                    modal.is_saving_paths = false;
                    if let Ok(entries) = result {
                        modal.custom_dirs = entries;
                    }
                    cx.notify();
                }
            },
        )
        .detach();
    }

    pub fn run_scan(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.scan_seq += 1;
        let seq = self.scan_seq;
        self.is_loading = true;
        self.unavailable.clear();
        self.confirming_link = None;
        self.matches.clear();
        self.selected_ids.clear();
        self.error = None;
        cx.notify();

        spawn_core(
            cx,
            async move {
                let scanner = core.scanner();
                let links = core
                    .blocking(move || scanner.list_unavailable_links())
                    .await;
                (links, core.scanner().scan_and_match_local_apps().await)
            },
            move |this, (links, res), cx| {
                if this.scan_seq != seq {
                    return;
                }
                this.is_loading = false;
                match links {
                    Ok(links) => this.unavailable = links,
                    Err(err) => this.app_store.update(cx, |store, cx| {
                        store.emit_toast(err.to_string(), NoticeTone::Error, cx);
                    }),
                }
                match res {
                    Ok(results) => {
                        this.apply_scan_results(results, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.to_string());
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn forget_link(&mut self, link: &yezi_core::services::UnavailableLink, cx: &mut Context<Self>) {
        if self.is_loading || self.is_importing || self.is_saving_paths {
            return;
        }
        if self.confirming_link.as_ref() != Some(&link.installation_id) {
            self.confirming_link = Some(link.installation_id.clone());
            cx.notify();
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let scanner = core.scanner();
        let link = link.clone();
        self.is_importing = true;
        self.confirming_link = None;
        cx.notify();
        spawn_core(
            cx,
            async move {
                core.blocking(move || {
                    scanner.forget_unavailable_link(&link.app_id, &link.installation_id)
                })
                .await
            },
            |this, result, cx| {
                this.is_importing = false;
                match result {
                    Ok(_) => {
                        this.app_store.update(cx, |s, cx| {
                            s.refresh_installed_apps(cx);
                            s.refresh_cached_updates(cx);
                        });
                        this.run_scan(cx);
                    }
                    Err(err) => {
                        this.app_store.update(cx, |store, cx| {
                            store.emit_toast(err.to_string(), NoticeTone::Error, cx);
                        });
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    /// 注入扫描结果并重置勾选为高置信默认值（供异步结果与无头单测共用）。
    pub fn apply_scan_results(&mut self, results: Vec<AppMatchResult>, cx: &mut Context<Self>) {
        self.selected_ids = default_selected_ids(&results);
        self.selected_source_by_id.clear();
        self.matches = results;
        self.is_loading = false;
        self.error = None;
        cx.notify();
    }

    pub fn toggle_select(&mut self, catalog_id: &str, cx: &mut Context<Self>) {
        if self.selected_ids.contains(catalog_id) {
            self.selected_ids.remove(catalog_id);
        } else if self.matches.iter().any(|m| {
            m.catalog_id == catalog_id
                && can_select_source(m, self.selected_source_by_id.get(catalog_id).copied())
        }) {
            self.selected_ids.insert(catalog_id.to_string());
        }
        cx.notify();
    }

    pub(super) fn eligible_count(&self) -> usize {
        self.matches
            .iter()
            .filter(|m| {
                can_select_source(m, self.selected_source_by_id.get(&m.catalog_id).copied())
            })
            .count()
    }

    pub fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        if self.selected_ids.len() == self.eligible_count() {
            self.selected_ids.clear();
        } else {
            self.selected_ids = self
                .matches
                .iter()
                .filter(|m| {
                    can_select_source(m, self.selected_source_by_id.get(&m.catalog_id).copied())
                })
                .map(|m| m.catalog_id.clone())
                .collect();
        }
        cx.notify();
    }

    pub fn select_high_confidence_only(&mut self, cx: &mut Context<Self>) {
        self.selected_ids = default_selected_ids(&self.matches);
        cx.notify();
    }

    pub fn select_source(&mut self, catalog_id: &str, index: usize, cx: &mut Context<Self>) {
        self.selected_source_by_id
            .insert(catalog_id.to_string(), index);
        cx.notify();
    }

    pub fn pick_add_custom_dir(&mut self, cx: &mut Context<Self>) {
        if self.is_loading || self.is_saving_paths || self.is_importing {
            return;
        }
        if self.custom_dirs.len() >= MAX_CUSTOM_SCAN_DIRS {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            if let Some(dir) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| {
                    this.is_scope_expanded = true;
                    let mut next: Vec<String> =
                        this.custom_dirs.iter().map(|d| d.path.clone()).collect();
                    let dir = dir.display().to_string();
                    if !next.contains(&dir) {
                        next.push(dir);
                        this.save_custom_dirs(next, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub fn remove_custom_dir(&mut self, path: &str, cx: &mut Context<Self>) {
        if self.is_saving_paths || self.is_loading || self.is_importing {
            return;
        }
        let next: Vec<String> = self
            .custom_dirs
            .iter()
            .filter(|d| d.path != path)
            .map(|d| d.path.clone())
            .collect();
        self.save_custom_dirs(next, cx);
    }

    fn save_custom_dirs(&mut self, dirs: Vec<String>, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let scanner = core.scanner();
        let previous: Vec<_> = self.custom_dirs.iter().map(|d| d.path.clone()).collect();
        let pending = global.writes.enqueue(
            &global.tokio,
            core,
            "setting:custom_scan_dirs".to_owned(),
            move || scanner.save_custom_scan_dirs(&dirs, &previous),
        );
        self.paths_revision = self.paths_revision.wrapping_add(1);
        let revision = self.paths_revision;
        self.is_saving_paths = true;
        self.path_error = None;
        cx.notify();
        let store = self.app_store.downgrade();
        cx.spawn(async move |this, cx| {
            let Ok(result) = pending.await else { return };
            if result.is_ok() {
                let _ = store.update(cx, |_, cx| cx.emit(AppEvent::CustomScanDirsChanged));
            }
            let _ = this.update(cx, |this, cx| {
                if this.paths_revision != revision {
                    return;
                }
                this.is_saving_paths = false;
                match result {
                    Ok(entries) => {
                        this.custom_dirs = entries;
                        this.run_scan(cx);
                    }
                    Err(err) => {
                        this.path_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub fn open_custom_scan_settings(&mut self, cx: &mut Context<Self>) {
        if self.is_importing {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
            s.navigate(ViewType::Settings, cx);
        });
    }

    pub fn start_import(&mut self, cx: &mut Context<Self>) {
        if self.is_importing || self.is_loading || self.selected_ids.is_empty() {
            return;
        }
        let requests = build_import_requests(
            &self.matches,
            &self.selected_ids,
            &self.selected_source_by_id,
        );
        if requests.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        self.is_importing = true;
        self.error = None;
        cx.notify();

        spawn_core(
            cx,
            async move { core.scanner().import_matched_apps(requests).await },
            |this, res, cx| {
                this.is_importing = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(imported_count) => {
                        this.app_store.update(cx, |s, cx| {
                            s.refresh_installed_apps(cx);
                            s.refresh_cached_updates(cx);
                            if imported_count > 0 {
                                let count_s = imported_count.to_string();
                                s.emit_toast(
                                    t_args(
                                        locale,
                                        "toast.batch_import_success",
                                        &[("count", count_s.as_str())],
                                    ),
                                    NoticeTone::Success,
                                    cx,
                                );
                            }
                            s.close_top_modal(cx);
                        });
                    }
                    Err(err) => {
                        let err_s = err.to_string();
                        this.error = Some(t_args(
                            locale,
                            "import_modal.import_failed",
                            &[("error", err_s.as_str())],
                        ));
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.is_importing {
            return;
        }
        self.app_store.update(cx, |s, cx| {
            s.close_top_modal(cx);
        });
    }
}
