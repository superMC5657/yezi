//! 核心事件消费：`CoreEvent` 实时帧、`Lagged` 快照重建与强类型 `AppEvent` 分发。

use super::*;

impl AppStore {
    /// 消费来自 `CoreRuntime` 的全部 10 类领域事件。
    pub fn handle_core_event(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::QuotaUpdated(ev) => {
                self.library.upsert_host_quota(ev.clone());
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::WatchUpdated(payload) => {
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
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::OAuthExpired => {
                self.library.oauth_user = None;
                self.clear_private_search_cache();
                let locale = Locale::current(cx);
                let msg = t(locale, "toast.github_auth_expired").to_string();
                self.push_toast_internal(msg, NoticeTone::Warning, cx);
                self.refresh_oauth_user(cx);
                cx.emit(AppEvent::OAuthChanged);
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::AffinityUpdated => {
                cx.emit(AppEvent::AffinityUpdated);
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::CatalogSynced => {
                self.live_catalog_sync_received = true;
                self.reload_catalog_and_custom(cx);
                cx.emit(AppEvent::CatalogSynced);
                cx.emit(AppEvent::CustomAppsChanged { app_id: None });
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::IconReady(payload) => {
                if let Some(icon_store) = &self.icon_store {
                    let result =
                        icon_store.update(cx, |store, cx| store.admit_core_icon_ready(payload, cx));
                    if result.accepted {
                        if let Some(path) = result.path {
                            let path_str = path.to_string_lossy().to_string();
                            self.catalog.patch_icons(&result.target_id, &path_str);
                            self.search
                                .list_cache
                                .patch_icon(&result.target_id, &path_str);
                            self.starred_session
                                .patch_icon(&result.target_id, &path_str);
                        }
                    }
                }
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::DownloadProgress(payload) => {
                let key = canonical_lookup_id(&payload.task_id);
                let meta = self.resolve_download_meta(&key, &payload.task_id);
                self.downloads.apply_progress(payload, meta);
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::UpdateCheckProgress(payload) => {
                self.library.is_checking_updates = true;
                self.library.update_check_progress = Some(payload.clone());
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::UpdateItemFound(item) => {
                self.library.upsert_update_item(item.clone());
                cx.emit(AppEvent::detail_cache_invalidate(item.app_id.clone()));
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
            CoreEvent::UpdateCheckFinished(_) => {
                self.library.is_checking_updates = false;
                self.library.update_check_progress = None;
                if let Some(global) = YeziGlobal::try_global(cx) {
                    if let Ok(cached) = global.core.updates().get_cached_updates() {
                        self.library.updates = cached;
                    }
                }
                crate::frame_trace::count("notify.store");
                cx.notify();
            }
        }
    }

    /// 消费事件泵 `Lagged` 触发的 `RuntimeSnapshot`：重建下载终态、更新快照、配额与 OAuth 用户态。
    pub fn handle_resync_snapshot(&mut self, snapshot: &RuntimeSnapshot, cx: &mut Context<Self>) {
        let catalog_ref = &self.catalog;
        let library_ref = &self.library;
        self.downloads
            .apply_resync_snapshot(&snapshot.downloads, |key| {
                resolve_download_meta_from(catalog_ref, library_ref, key, key)
            });
        self.library.updates = snapshot.cached_updates.clone();
        self.library
            .replace_host_quotas(snapshot.host_quotas.clone());
        self.library.oauth_user = snapshot.oauth_user.clone();
        self.starred_session
            .note_login(self.library.oauth_user.as_ref().map(|u| u.login.as_str()));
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
                if self.library.oauth_user.is_none() {
                    self.clear_private_search_cache();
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
            AppEvent::AffinityUpdated => {}
            AppEvent::ViewNearBottom { .. } => {}
        }
        cx.emit(event);
        crate::frame_trace::count("notify.store");
        cx.notify();
    }
}
