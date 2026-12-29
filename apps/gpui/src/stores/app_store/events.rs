//! 核心事件消费：`CoreEvent` 实时帧、`Lagged` 快照重建与强类型 `AppEvent` 分发。

use super::*;
use crate::stores::Resource;

#[derive(Default)]
pub(super) struct CoreChanges {
    resources: HashSet<Resource>,
    structural: bool,
}

impl AppStore {
    pub(crate) fn recovery_versions(&self) -> (u64, u64) {
        (self.oauth_load_seq, self.updates_revision)
    }
    pub(crate) fn track_task(&self, id: &str, window: &mut gpui::Window) {
        self.track(Resource::Task(canonical_lookup_id(id)), window);
    }

    pub(crate) fn track(&self, resource: Resource, window: &mut gpui::Window) {
        self.views.track(resource, window);
    }

    pub(super) fn bind_icon_writes(&mut self, cx: &mut Context<Self>) {
        if self.icon_subscription.is_some() {
            return;
        }
        if let Some(icons) = &self.icon_store {
            self.icon_subscription = Some(cx.subscribe(
                icons,
                |store, _, writes: &crate::stores::icon_store::IconWrites, _| {
                    store.catalog.patch_icon_batch(&writes.0);
                    for (key, path) in &writes.0 {
                        store.search.list_cache.patch_icon(key, path);
                        store.starred_session.patch_icon(key, path);
                    }
                },
            ));
        }
    }

    /// 消费来自 `CoreRuntime` 的全部 10 类领域事件。
    pub fn handle_core_event(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        self.handle_pumped_event(event, false, cx);
    }

    pub(crate) fn handle_pumped_event(
        &mut self,
        event: &CoreEvent,
        covered: bool,
        cx: &mut Context<Self>,
    ) {
        let mut changes = self.pending_changes.take().unwrap_or_else(|| {
            let store = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = store.update(cx, |store, cx| {
                    let Some(changes) = store.pending_changes.take() else {
                        return;
                    };
                    if !changes.resources.is_empty() {
                        crate::frame_trace::count("notify.resources");
                        store.views.notify(&changes.resources, cx);
                    }
                    if changes.structural {
                        crate::frame_trace::count("notify.store");
                        cx.notify();
                    }
                });
            });
            CoreChanges::default()
        });
        match event {
            CoreEvent::PluginsChanged(revision) => self.refresh_plugins(*revision, cx),
            CoreEvent::QuotaUpdated(ev) => {
                if !self.startup_loaded {
                    self.startup_quota_updates.insert(ev.resource.key(&ev.host));
                }
                changes.resources.insert(Resource::Quotas);
                self.library.upsert_host_quota(ev.clone());
            }
            CoreEvent::WatchUpdated(payload) if !self.library.accepts_watch_update(payload) => {}
            CoreEvent::WatchUpdated(payload) => {
                changes.structural = true;
                self.watch_check.note_change(&payload.app_id);
                self.library.push_watch_notification(payload.clone());
                let name = self
                    .catalog
                    .find_by_id(&payload.app_id)
                    .map(|s| s.core.name.clone())
                    .unwrap_or_else(|| payload.app_id.clone());
                let locale = Locale::current(cx);
                let msg = t_args(
                    locale,
                    "toast.watch_update_released",
                    &[
                        ("name", name.as_str()),
                        ("version", payload.version.as_str()),
                    ],
                );
                self.push_toast_internal(msg, NoticeTone::Info, cx);
            }
            // Recovery has already applied (or deliberately omitted) the identity.
            CoreEvent::OAuthExpired if covered => {
                self.reload_session_notifications(cx);
                self.platform_filter.clear_failed_platforms();
                self.platform_filter.advance_backfill_seq();
                self.oauth_load_seq = self.oauth_load_seq.wrapping_add(1);
                // The identity snapshot is authoritative. Still evict private data if
                // the same account logged in again, or its identity was unreadable.
                self.repository_stars.reset();
                self.clear_private_search_cache(cx);
                cx.emit(AppEvent::OAuthChanged);
            }
            CoreEvent::OAuthExpired => {
                self.reload_session_notifications(cx);
                self.platform_filter.clear_failed_platforms();
                self.platform_filter.advance_backfill_seq();
                changes.structural = true;
                self.library.oauth_user = None;
                self.repository_stars.reset();
                self.clear_private_search_cache(cx);
                let locale = Locale::current(cx);
                let msg = t(locale, "toast.github_auth_expired").to_string();
                self.push_toast_internal(msg, NoticeTone::Warning, cx);
                self.refresh_oauth_user(cx);
                cx.emit(AppEvent::OAuthChanged);
            }
            CoreEvent::AffinityUpdated => {
                cx.emit(AppEvent::AffinityUpdated);
            }
            CoreEvent::CatalogSynced => {
                changes.structural = true;
                let core = YeziGlobal::try_global(cx).map(|global| Arc::clone(&global.core));
                let token = core
                    .as_ref()
                    .and_then(|core| core.startup_catalog_sync_token());
                self.deliver_catalog_sync(token, covered, cx);
                if let (Some(core), Some(token)) = (core, token) {
                    core.acknowledge_startup_catalog_sync(token);
                }
            }
            CoreEvent::IconReady(payload) => {
                self.bind_icon_writes(cx);
                if let Some(icon_store) = &self.icon_store {
                    icon_store.update(cx, |store, cx| store.admit_core_icon_ready(payload, cx));
                }
            }
            CoreEvent::DownloadProgress(payload) => {
                if let Some((key, list_changed)) =
                    self.downloads.apply_progress_with(payload, covered, |key| {
                        resolve_download_meta_from(
                            &self.catalog,
                            &self.library,
                            key,
                            &payload.task_id,
                        )
                    })
                {
                    self.download_events_revision = self.download_events_revision.wrapping_add(1);
                    if self.startup_lanes != 0 {
                        self.download_events_by_id
                            .insert(key.clone(), self.download_events_revision);
                    }
                    changes.resources.insert(Resource::Task(key));
                    if list_changed {
                        self.downloads_revision = self.downloads_revision.wrapping_add(1);
                        changes.resources.insert(Resource::DownloadList);
                    }
                }
            }
            CoreEvent::UpdateCheckProgress(payload) => {
                changes.resources.insert(Resource::UpdateCheck);
                if payload.checked == 0 {
                    self.update_stream_invalidated = false;
                }
                self.library.is_checking_updates = true;
                self.library.update_check_progress = Some(payload.clone());
            }
            CoreEvent::UpdateItemFound(_) if self.update_stream_invalidated => {}
            CoreEvent::UpdateItemFound(item) => {
                self.updates_revision = self.updates_revision.wrapping_add(1);
                changes.resources.insert(Resource::Updates);
                self.library.upsert_update_item(Arc::clone(item));
                cx.emit(AppEvent::detail_cache_invalidate(item.app_id.clone()));
            }
            CoreEvent::UpdateCheckFinished(_) => {
                changes.resources.insert(Resource::Updates);
                self.library.is_checking_updates = false;
                self.library.update_check_progress = None;
                // A replayed finish must not cancel a pending catalog refresh.
                if !covered {
                    self.updates_revision = self.updates_revision.wrapping_add(1);
                    self.refresh_cached_updates(cx);
                }
            }
        }

        self.pending_changes = Some(changes);
    }

    fn invalidate_update_stream(&mut self) {
        self.update_source_revision = self.update_source_revision.wrapping_add(1);
        self.updates_revision = self.updates_revision.wrapping_add(1);
        self.update_stream_invalidated = true;
    }

    pub(super) fn invalidate_updates(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.invalidate_update_stream();
        if let Some(id) = id {
            self.library.remove_updates_for(id);
        } else {
            self.library.replace_updates(Vec::new());
        }
        self.refresh_cached_updates(cx);
        cx.notify();
    }

    pub(super) fn deliver_catalog_sync(
        &mut self,
        token: Option<u64>,
        updates_restored: bool,
        cx: &mut Context<Self>,
    ) {
        if token.is_some() && self.delivered_startup_catalog_token == token {
            return;
        }
        if token.is_some() {
            self.delivered_startup_catalog_token = token;
        }
        if updates_restored {
            // The snapshot already reflects this catalog. Only pre-sync work is stale.
            self.invalidate_update_stream();
            self.reload_catalog_rows(cx);
        } else {
            self.reload_catalog_and_custom(cx);
        }
        cx.emit(AppEvent::CatalogSynced);
        cx.emit(AppEvent::CustomAppsChanged { app_id: None });
    }

    /// 消费事件泵 `Lagged` 触发的 `RuntimeSnapshot`：重建下载终态、更新快照、配额与 OAuth 用户态。
    pub fn handle_resync_snapshot(&mut self, snapshot: &RuntimeSnapshot, cx: &mut Context<Self>) {
        if snapshot.generation <= self.last_resync_generation {
            return;
        }
        self.last_resync_generation = snapshot.generation;
        self.refresh_plugins(snapshot.plugin_revision, cx);
        let catalog_ref = &self.catalog;
        let library_ref = &self.library;
        self.downloads
            .apply_resync_snapshot(&snapshot.downloads, |key| {
                resolve_download_meta_from(catalog_ref, library_ref, key, key)
            });
        if let Some(updates) = &snapshot.cached_updates {
            self.updates_revision = self.updates_revision.wrapping_add(1);
            self.library.replace_updates(updates.clone());
        }
        if let Some(quotas) = &snapshot.host_quotas {
            self.library.replace_host_quotas(quotas.clone());
        }
        if let Some(user) = &snapshot.oauth_user {
            self.apply_oauth_user(user.clone(), cx);
        }
        crate::frame_trace::count("notify.store");
        cx.notify();
    }

    /// 分发进程内 `AppEvent`：同步应用 `AppStore` 状态并广播给所有 `cx.subscribe` 监听者。
    pub fn trigger_app_event(&mut self, event: AppEvent, cx: &mut Context<Self>) {
        match &event {
            AppEvent::CustomAppsChanged { app_id } => {
                if let Some(id) = app_id.as_deref() {
                    self.library.note_optimistic_move_in(id);
                }
                self.reload_custom_apps(cx);
            }
            AppEvent::DataImported => {
                self.reload_after_data_import(cx);
            }
            AppEvent::OAuthChanged => {
                self.reload_session_notifications(cx);
                self.platform_filter.clear_failed_platforms();
                self.platform_filter.advance_backfill_seq();
                self.repository_stars.reset();
                if self.library.oauth_user.is_none() {
                    self.clear_private_search_cache(cx);
                }
                self.refresh_oauth_user(cx);
                self.refresh_cached_updates(cx);
            }
            AppEvent::DetailCacheInvalidate { .. } => {}
            AppEvent::Toast(spec) => {
                if let Some(toast_store) = &self.toast_store {
                    let text = spec.text.clone();
                    let tone = spec.tone;
                    toast_store.update(cx, |store, cx| {
                        store.show(text, tone, cx);
                    });
                }
            }
            AppEvent::ResetPlatformFilter => {
                self.platform_filter.reset();
                self.persist_platform_filter(cx);
            }
            AppEvent::CatalogSynced => {
                self.reload_catalog_and_custom(cx);
            }
            AppEvent::AffinityUpdated
            | AppEvent::ImportedSettingsReady
            | AppEvent::CustomScanDirsChanged
            | AppEvent::RepositoryStar { .. } => {}
            AppEvent::ViewNearBottom { .. } => {}
        }
        let notify = !matches!(
            event,
            AppEvent::ViewNearBottom { .. }
                | AppEvent::Toast(_)
                | AppEvent::DetailCacheInvalidate { .. }
                | AppEvent::AffinityUpdated
        );
        cx.emit(event);
        if notify {
            crate::frame_trace::count("notify.store");
            cx.notify();
        }
    }
}
