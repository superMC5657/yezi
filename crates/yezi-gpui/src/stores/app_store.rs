//! 全局响应式根状态协调器（`AppStore`）：
//! 统一装载启动快照、消费 10 类 `CoreEvent` 与 `Lagged` 快照重建、
//! 分发 8 类强类型 `AppEvent`，并暴露跨视图同源派生选择器。

use crate::app_runtime::{
    on_core_event, on_resync_snapshot, spawn_core, CoreEventSubscription, YeziGlobal,
};
use crate::components::{ToastStore, TOAST_MAX_QUEUE};
use crate::i18n::{t, t_args, Locale};
use crate::stores::app_event::{AppEvent, ToastSpec};
use crate::stores::catalog_store::CatalogStore;
use crate::stores::download_store::{DownloadStore, DownloadTaskMeta};
use crate::stores::icon_store::{
    is_local_image_path, is_remote_http_url, AdmitIconHitArgs, IconStore,
};
use crate::stores::library_store::LibraryStore;
use crate::stores::navigation::{
    InstallConfirmKind, InstallConfirmRequest, OpenModal, ViewFocus, ViewType,
};
use crate::stores::platform_filter::{
    pick_platform_filter_pref, select_list_lite_targets, PlatformCounts, PlatformFilterStore,
    PlatformId, LEGACY_UI_PREF_PLATFORM_FILTER_KEY, LITE_BATCH_SIZE, LITE_TARGET_CAP,
    UI_PREF_PLATFORM_FILTER_KEY,
};
use crate::stores::repo_enrich_cache::RepoEnrichCache;
use crate::stores::search_store::SearchStore;
use crate::stores::selectors::{
    build_apps_by_id, host_platform, merge_apps_for_platform_counts, select_favorites_view_apps,
    select_platform_counts, select_platform_filtered_apps, select_platform_filtered_installed,
    select_platform_filtered_updates, sidebar_favorites_count, sidebar_pending_count,
    sidebar_updates_count, PendingGroupCounts,
};
use crate::stores::starred_store::StarredSessionStore;
use crate::theme::{set_font_scale, set_theme_preference, set_ui_scale, NoticeTone, YeziTheme};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use yezi_core::db::{CustomAppEntry, UI_PREF_RECENT_VIEWS_MASK};
use yezi_core::events::CoreEvent;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::github::models::CatalogItem;
use yezi_core::models::{
    AppSummary, InstalledApp, UpdateItem, UpdateRule, WatchUpdatedPayload, WatchedApp,
};
use yezi_core::oauth::OAuthUser;
use yezi_core::runtime::{CoreRuntime, RuntimeSnapshot};
use yezi_core::services::RecentlyViewedApp;

#[derive(Clone)]
struct GlobalAppStore(Entity<AppStore>);

impl Global for GlobalAppStore {}

/// 启动期一次性快照批次（后台线程装配，主线程一次性合入）。
struct StartupSyncSnapshot {
    settings: HashMap<String, String>,
    favorites: Vec<String>,
    watched: Vec<WatchedApp>,
    watch_notifications: Vec<WatchUpdatedPayload>,
    cached_updates: Vec<UpdateItem>,
    update_rules: Vec<UpdateRule>,
    custom_entries: Vec<CustomAppEntry>,
    downloads: Vec<yezi_core::models::DownloadTask>,
    catalog_apps: Vec<AppSummary>,
    installed_apps: Vec<InstalledApp>,
    recent_views: Vec<RecentlyViewedApp>,
    oauth_user: Option<OAuthUser>,
    host_quotas: Vec<yezi_core::models::HostQuotaEvent>,
    startup_catalog_synced: bool,
}

/// 下载任务元数据解析（分离借用以兼容 `self.downloads` 可变更新）。
fn resolve_download_meta_from(
    catalog: &CatalogStore,
    library: &LibraryStore,
    key: &str,
    raw_id: &str,
) -> DownloadTaskMeta {
    let lookup_key = canonical_lookup_id(key);
    let summary = catalog
        .full_merged_catalog_apps
        .iter()
        .find(|a| canonical_lookup_id(&a.core.id) == lookup_key)
        .or_else(|| catalog.find_by_id(raw_id));
    if let Some(s) = summary {
        return DownloadTaskMeta {
            app_name: s.core.name.clone(),
            icon: (!s.core.icon.trim().is_empty()).then(|| s.core.icon.clone()),
            icon_bg: (!s.core.icon_bg.trim().is_empty()).then(|| s.core.icon_bg.clone()),
        };
    }
    if let Some(inst) = library
        .installed_apps
        .iter()
        .find(|i| canonical_lookup_id(&i.app_id) == lookup_key)
    {
        return DownloadTaskMeta {
            app_name: inst.app_name.clone(),
            icon: inst.icon.clone(),
            icon_bg: inst.icon_bg.clone(),
        };
    }
    DownloadTaskMeta {
        app_name: raw_id.split('/').next_back().unwrap_or(raw_id).to_string(),
        icon: None,
        icon_bg: None,
    }
}

/// 应用全局响应式根状态 Store（GPUI `Entity<AppStore>` + `EventEmitter<AppEvent>`）。
pub struct AppStore {
    pub catalog: CatalogStore,
    pub platform_filter: PlatformFilterStore,
    pub library: LibraryStore,
    pub downloads: DownloadStore,
    pub navigation: crate::stores::navigation::NavigationStore,
    pub search: SearchStore,
    pub enrich_cache: RepoEnrichCache,
    pub starred_session: StarredSessionStore,
    toast_store: Option<Entity<ToastStore>>,
    icon_store: Option<Entity<IconStore>>,
    core_subs: Vec<CoreEventSubscription>,
    startup_loaded: bool,
    live_catalog_sync_received: bool,
    catalog_load_seq: u64,
    custom_reload_seq: u64,
    installed_hydrate_seq: u64,
    batch_update_seq: u64,
    /// 平台回填写回目录后递增，供持有本地列表副本的视图判断是否需重读。
    pub platform_backfill_generation: u64,
    pub is_refreshing_watched: bool,
}

impl EventEmitter<AppEvent> for AppStore {}

impl AppStore {
    /// 构造 `AppStore` 并绑定全局 `IconStore` / `ToastStore`；不主动触发异步加载（供单测灵活控制）。
    pub fn new(cx: &mut App) -> Self {
        let icon_store = Some(match IconStore::try_global(cx) {
            Some(existing) => existing,
            None => {
                let entity = cx.new(|_| IconStore::new());
                IconStore::install_global(cx, entity.clone());
                entity
            }
        });
        let toast_store = Some(match ToastStore::try_global(cx) {
            Some(existing) => existing,
            None => {
                let entity = cx.new(|_| ToastStore::new());
                ToastStore::install_global(cx, entity.clone());
                entity
            }
        });
        if crate::stores::AssetImageCache::try_global(cx).is_none() {
            let cache = cx.new(|_| crate::stores::AssetImageCache::new());
            crate::stores::AssetImageCache::install_global(cx, cache);
        }

        let mut store = Self {
            catalog: CatalogStore::new(),
            platform_filter: PlatformFilterStore::new(),
            library: LibraryStore::new(),
            downloads: DownloadStore::new(),
            navigation: crate::stores::navigation::NavigationStore::new(),
            search: SearchStore::new(),
            enrich_cache: RepoEnrichCache::new(),
            starred_session: StarredSessionStore::new(),
            toast_store,
            icon_store,
            core_subs: Vec::new(),
            startup_loaded: false,
            live_catalog_sync_received: false,
            catalog_load_seq: 0,
            custom_reload_seq: 0,
            installed_hydrate_seq: 0,
            batch_update_seq: 0,
            platform_backfill_generation: 0,
            is_refreshing_watched: false,
        };

        if let Some(global) = YeziGlobal::try_global(cx) {
            store.load_ui_prefs_sync(&global.core);
        }
        store
    }

    /// 初始化全局 `AppStore`、挂载 `CoreEvent` 与 `resync_snapshot` 监听器并开始装载启动快照。
    pub fn init(cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|cx| Self::new(cx));
        Self::install_global(cx, entity.clone());

        let weak_ev = entity.downgrade();
        let ev_sub = on_core_event(cx, move |event, cx| {
            let _ = weak_ev.update(cx, |store, cx| {
                store.handle_core_event(event, cx);
            });
        });

        let weak_resync = entity.downgrade();
        let resync_sub = on_resync_snapshot(cx, move |snapshot, cx| {
            let _ = weak_resync.update(cx, |store, cx| {
                store.handle_resync_snapshot(snapshot, cx);
            });
        });

        entity.update(cx, |store, cx| {
            store.core_subs.push(ev_sub);
            store.core_subs.push(resync_sub);
            if YeziGlobal::try_global(cx).is_some() {
                store.load_startup_snapshot(cx);
            }
        });

        entity
    }

    pub fn install_global(cx: &mut App, store: Entity<Self>) {
        cx.set_global(GlobalAppStore(store));
    }

    pub fn global(cx: &App) -> &Entity<Self> {
        &cx.global::<GlobalAppStore>().0
    }

    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalAppStore>().map(|g| g.0.clone())
    }

    pub fn toast_store(&self) -> Option<Entity<ToastStore>> {
        self.toast_store.clone()
    }

    pub fn icon_store(&self) -> Option<Entity<IconStore>> {
        self.icon_store.clone()
    }

    pub fn is_startup_loaded(&self) -> bool {
        self.startup_loaded
    }

    fn load_ui_prefs_sync(&mut self, core: &CoreRuntime) {
        let settings = core.settings();
        let (raw_platform, needs_migration) = pick_platform_filter_pref(
            settings
                .ui_prefs_get(UI_PREF_PLATFORM_FILTER_KEY)
                .ok()
                .flatten(),
            settings
                .ui_prefs_get(LEGACY_UI_PREF_PLATFORM_FILTER_KEY)
                .ok()
                .flatten(),
        );
        self.platform_filter.load_from_pref(raw_platform.as_deref());
        if needs_migration {
            let serialized = self.platform_filter.serialize_selected();
            if let Err(err) = settings.ui_prefs_set(UI_PREF_PLATFORM_FILTER_KEY, &serialized) {
                log::warn!(target: "app", "failed to migrate legacy platform filter ui_pref: {err}");
            }
        }

        let raw_mask = settings
            .ui_prefs_get(UI_PREF_RECENT_VIEWS_MASK)
            .ok()
            .flatten();
        self.catalog.recent_views_mask =
            crate::stores::catalog_store::RecentViewsMask::from_json(raw_mask.as_deref());
    }

    fn persist_platform_filter(&self, cx: &App) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let serialized = self.platform_filter.serialize_selected();
        if let Err(err) = global
            .core
            .settings()
            .ui_prefs_set(UI_PREF_PLATFORM_FILTER_KEY, &serialized)
        {
            log::warn!(target: "app", "failed to persist platform filter ui_pref: {err}");
        }
    }

    fn persist_recent_views_mask(&self, cx: &App) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let serialized = self.catalog.recent_views_mask.to_json();
        if let Err(err) = global
            .core
            .settings()
            .ui_prefs_set(UI_PREF_RECENT_VIEWS_MASK, &serialized)
        {
            log::warn!(target: "app", "failed to persist recent views mask ui_pref: {err}");
        }
    }

    /// 启动快照装载：`search_apps("")` + `consume_startup_catalog_synced` + `get_settings` + `get_favorites` +
    /// `get_watched_apps` + `get_watch_notifications` + `get_installed_apps` + `get_cached_updates` +
    /// `get_update_rules` + `list_custom_apps` + `get_recently_viewed_apps` + `get_oauth_user` + Top 30 图标预热。
    pub fn load_startup_snapshot(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move {
                let settings = core.settings().get_settings().unwrap_or_default();
                let favorites = core.social().get_favorites().unwrap_or_default();
                let watched = core.social().get_watched_apps().unwrap_or_default();
                let watch_notifications =
                    core.social().get_watch_notifications().unwrap_or_default();
                let cached_updates = core.updates().get_cached_updates().unwrap_or_default();
                let update_rules = core.updates().get_update_rules().unwrap_or_default();
                let custom_entries = core.custom().list_custom_apps(true).unwrap_or_default();
                let downloads = core.installer().downloads_snapshot();

                let catalog_facade = core.catalog();
                let installer_facade = core.installer();
                let social_facade = core.social();
                let oauth_facade = core.oauth();
                let (catalog_res, installed_res, recent_res, oauth_res) = tokio::join!(
                    catalog_facade.search_apps("", None, None),
                    installer_facade.get_installed_apps(),
                    social_facade.get_recently_viewed_apps(),
                    oauth_facade.get_oauth_user(),
                );
                let startup_catalog_synced = core.catalog().consume_startup_catalog_synced();
                let host_quotas = core
                    .state
                    .db()
                    .ok()
                    .and_then(|db| db.list_host_quotas().ok())
                    .unwrap_or_default();

                StartupSyncSnapshot {
                    settings,
                    favorites,
                    watched,
                    watch_notifications,
                    cached_updates,
                    update_rules,
                    custom_entries,
                    downloads,
                    catalog_apps: catalog_res.unwrap_or_default(),
                    installed_apps: installed_res.unwrap_or_default(),
                    recent_views: recent_res.unwrap_or_default(),
                    oauth_user: oauth_res.ok().flatten(),
                    host_quotas,
                    startup_catalog_synced,
                }
            },
            |this, snap, cx| {
                this.apply_persisted_settings_map(&snap.settings, cx);
                this.library.set_favorites_from_raw(&snap.favorites);
                this.library.set_watched_from_entries(&snap.watched);
                this.library
                    .merge_watch_notifications(snap.watch_notifications);
                this.library.updates = snap.cached_updates;
                this.library.update_rules = snap.update_rules;
                this.library
                    .set_custom_app_entries(snap.custom_entries.clone());
                this.catalog
                    .sync_local_library_from_entries(&snap.custom_entries);
                this.catalog.set_full_catalog_apps(snap.catalog_apps);
                this.library.set_installed_apps(snap.installed_apps);
                this.catalog.set_recently_viewed(snap.recent_views);
                this.library.oauth_user = snap.oauth_user;
                this.starred_session
                    .note_login(this.library.oauth_user.as_ref().map(|u| u.login.as_str()));
                if !snap.host_quotas.is_empty() {
                    this.library.replace_host_quotas(snap.host_quotas);
                }
                let catalog_ref = &this.catalog;
                let library_ref = &this.library;
                this.downloads
                    .apply_resync_snapshot(&snap.downloads, |key| {
                        resolve_download_meta_from(catalog_ref, library_ref, key, key)
                    });
                this.startup_loaded = true;

                this.preheat_top_30_icons(cx);
                this.hydrate_missing_installed_platforms(cx);
                this.hydrate_uncataloged_favorites(cx);

                if snap.startup_catalog_synced && !this.live_catalog_sync_received {
                    this.reload_catalog_and_custom(cx);
                    cx.emit(AppEvent::CatalogSynced);
                    cx.emit(AppEvent::CustomAppsChanged { app_id: None });
                }

                cx.notify();
            },
        )
        .detach();
    }

    fn apply_persisted_settings_map(
        &mut self,
        map: &HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        self.library.apply_persisted_settings(map);
        self.catalog
            .set_show_custom(self.library.settings.show_custom);
        Locale::set(cx, self.library.settings.language);
        if YeziTheme::try_global(cx).is_some() {
            set_theme_preference(self.library.settings.theme, None, cx);
            set_ui_scale(self.library.settings.ui_scale, None, cx);
            set_font_scale(self.library.settings.font_scale, None, cx);
        }
    }

    /// 预热权威目录前 30 个远端/本地图标至 `IconStore`。
    pub fn preheat_top_30_icons(&self, cx: &mut App) {
        let Some(icon_store) = self.icon_store.clone() else {
            return;
        };
        let top_apps: Vec<(String, String)> = self
            .catalog
            .full_catalog_apps
            .iter()
            .take(30)
            .filter(|a| !a.core.icon.trim().is_empty())
            .map(|a| (a.core.id.clone(), a.core.icon.trim().to_string()))
            .collect();
        if top_apps.is_empty() {
            return;
        }
        icon_store.update(cx, |store, cx| {
            let mut remote_rows: Vec<(&str, &str)> = Vec::new();
            for (id, icon) in &top_apps {
                if is_remote_http_url(icon) {
                    remote_rows.push((id.as_str(), icon.as_str()));
                } else if is_local_image_path(Path::new(icon)) {
                    store.admit_icon_hit(
                        AdmitIconHitArgs::local(id.as_str(), PathBuf::from(icon)),
                        cx,
                    );
                }
            }
            if !remote_rows.is_empty() {
                store.queue_assembled_row_icons(&remote_rows, cx);
            }
        });
    }

    /// 为不在 `full_merged_catalog_apps` 内的已装应用（含被隐藏目录项）批量读取本地缓存详情补齐平台。
    pub fn hydrate_missing_installed_platforms(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let catalog_keys: HashSet<String> = self
            .catalog
            .full_merged_catalog_apps
            .iter()
            .map(|a| canonical_lookup_id(&a.core.id))
            .collect();

        let missing: Vec<String> = self
            .library
            .installed_apps
            .iter()
            .map(|inst| canonical_lookup_id(&inst.app_id))
            .filter(|key| {
                !key.is_empty()
                    && !catalog_keys.contains(key)
                    && !self.library.installed_hydrated_by_id.contains_key(key)
            })
            .collect();
        if missing.is_empty() {
            return;
        }

        self.installed_hydrate_seq = self.installed_hydrate_seq.wrapping_add(1);
        let seq = self.installed_hydrate_seq;
        let core = Arc::clone(&global.core);
        let req_ids = missing.clone();

        spawn_core(
            cx,
            async move {
                let res = core.detail().get_cached_app_details_batch(req_ids).await;
                (missing, res)
            },
            move |this, (requested, res), cx| {
                if this.installed_hydrate_seq != seq {
                    return;
                }
                if let Ok(rows) = res {
                    let mut changed = false;
                    for (req_key, item_opt) in requested.into_iter().zip(rows) {
                        if let Some(summary) = item_opt {
                            let canonical = canonical_lookup_id(&summary.core.id);
                            this.library
                                .installed_hydrated_by_id
                                .insert(req_key, summary.clone());
                            if !canonical.is_empty() {
                                this.library
                                    .installed_hydrated_by_id
                                    .insert(canonical, summary);
                            }
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    fn resolve_download_meta(&self, key: &str, raw_id: &str) -> DownloadTaskMeta {
        resolve_download_meta_from(&self.catalog, &self.library, key, raw_id)
    }

    fn push_toast_internal(
        &self,
        text: impl Into<SharedString>,
        tone: NoticeTone,
        cx: &mut Context<Self>,
    ) {
        let text: SharedString = text.into();
        if let Some(toast_store) = &self.toast_store {
            let text_clone = text.clone();
            toast_store.update(cx, |store, cx| {
                // 在无 Window 的纯 Entity 测试下安全兜底
                let _ = TOAST_MAX_QUEUE;
                store.show(text_clone, tone, cx);
            });
        }
        cx.emit(AppEvent::Toast(ToastSpec::new(text, tone)));
    }

    /// 对外投递 Toast 并广播 `AppEvent::Toast`。
    pub fn emit_toast(
        &mut self,
        text: impl Into<SharedString>,
        tone: NoticeTone,
        cx: &mut Context<Self>,
    ) {
        self.push_toast_internal(text, tone, cx);
    }

    /// 消费来自 `CoreRuntime` 的全部 10 类领域事件。
    pub fn handle_core_event(&mut self, event: &CoreEvent, cx: &mut Context<Self>) {
        match event {
            CoreEvent::QuotaUpdated(ev) => {
                self.library.upsert_host_quota(ev.clone());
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
                cx.notify();
            }
            CoreEvent::AffinityUpdated => {
                cx.emit(AppEvent::AffinityUpdated);
                cx.notify();
            }
            CoreEvent::CatalogSynced => {
                self.live_catalog_sync_received = true;
                self.reload_catalog_and_custom(cx);
                cx.emit(AppEvent::CatalogSynced);
                cx.emit(AppEvent::CustomAppsChanged { app_id: None });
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
                cx.notify();
            }
            CoreEvent::DownloadProgress(payload) => {
                let key = canonical_lookup_id(&payload.task_id);
                let meta = self.resolve_download_meta(&key, &payload.task_id);
                self.downloads.apply_progress(payload, meta);
                cx.notify();
            }
            CoreEvent::UpdateCheckProgress(payload) => {
                self.library.is_checking_updates = true;
                self.library.update_check_progress = Some(payload.clone());
                cx.notify();
            }
            CoreEvent::UpdateItemFound(item) => {
                self.library.upsert_update_item(item.clone());
                cx.emit(AppEvent::detail_cache_invalidate(item.app_id.clone()));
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
        cx.notify();
    }

    // ── 导航与弹窗指令 ─────────────────────────────────────────────────────────

    pub fn current_view(&self) -> ViewType {
        self.navigation.current_view
    }

    pub fn navigate(&mut self, view: ViewType, cx: &mut Context<Self>) -> bool {
        let changed = self.navigation.navigate(view);
        if changed {
            self.platform_filter.clear_view_counts_on_switch();
            cx.notify();
        }
        changed
    }

    pub fn navigate_with_focus(
        &mut self,
        view: ViewType,
        focus: Option<ViewFocus>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.navigation.view_focus = focus;
        let changed = self.navigation.navigate(view);
        if changed {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
        changed
    }

    pub fn open_category(&mut self, category: impl Into<String>, cx: &mut Context<Self>) {
        let prev = self.navigation.current_view;
        self.navigation.open_category(category);
        if self.navigation.current_view != prev {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
    }

    pub fn open_launchpad_item(&mut self, app_id: impl Into<String>, cx: &mut Context<Self>) {
        let prev = self.navigation.current_view;
        self.navigation.open_launchpad_item(app_id);
        if self.navigation.current_view != prev {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
    }

    pub fn navigate_str(&mut self, raw: &str, cx: &mut Context<Self>) -> bool {
        let prev = self.navigation.current_view;
        let ok = self.navigation.navigate_str(raw);
        if ok && self.navigation.current_view != prev {
            self.platform_filter.clear_view_counts_on_switch();
        }
        if ok {
            cx.notify();
        }
        ok
    }

    pub fn open_modal(&mut self, modal: OpenModal, cx: &mut Context<Self>) {
        self.navigation.push_modal(modal);
        cx.notify();
    }

    pub fn close_top_modal(&mut self, cx: &mut Context<Self>) -> Option<OpenModal> {
        let closed = self.navigation.close_top_modal();
        if closed.is_some() {
            cx.notify();
        }
        closed
    }

    pub fn replace_or_open_app_detail(
        &mut self,
        app_id: String,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(OpenModal::AppDetail {
            app_id: existing_id,
            force_refresh: existing_force,
        }) = self.navigation.modal_stack.last_mut()
        {
            *existing_id = app_id;
            *existing_force = force_refresh;
            cx.notify();
            return;
        }
        self.open_modal(
            OpenModal::AppDetail {
                app_id,
                force_refresh,
            },
            cx,
        );
    }

    pub fn has_blocking_modal(&self) -> bool {
        self.navigation
            .modal_stack
            .iter()
            .any(|m| matches!(m, OpenModal::InstallConfirm(_)))
    }

    pub fn remove_install_confirm_modal(&mut self, cx: &mut Context<Self>) -> bool {
        let before = self.navigation.modal_stack.len();
        if let Some(pos) = self
            .navigation
            .modal_stack
            .iter()
            .rposition(|m| matches!(m, OpenModal::InstallConfirm(_)))
        {
            self.navigation.modal_stack.remove(pos);
        }
        let changed = self.navigation.modal_stack.len() != before;
        if changed {
            cx.notify();
        }
        changed
    }

    /// 取消安全门禁确认弹窗并清理挂起状态。
    pub fn cancel_install_confirm(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        self.remove_install_confirm_modal(cx);
        if matches!(request.kind, InstallConfirmKind::UnverifiedAsset { .. }) {
            // 门禁挂起的任务可能仍处于活跃态，`dismiss_task` 对活跃任务无效，需直接移除。
            self.downloads.remove_task(&request.app_id);
        }
        cx.notify();
    }

    /// 确认安全门禁弹窗，按请求类型继续安装或以 `allow_unverified = true` 重试。
    pub fn confirm_install_from_gate(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        self.remove_install_confirm_modal(cx);
        match &request.kind {
            InstallConfirmKind::DeepLink => {
                self.quick_install(&request.app_id, cx);
            }
            InstallConfirmKind::UnverifiedAsset {
                asset_name,
                custom_install_dir,
                is_update,
            } => {
                self.install_app_with_options(
                    &request.app_id,
                    asset_name.clone(),
                    custom_install_dir.clone(),
                    *is_update,
                    true,
                    cx,
                );
            }
        }
    }

    pub fn save_scroll_offset(&mut self, view: ViewType, offset: f32) {
        self.navigation.save_scroll_offset(view, offset);
    }

    pub fn scroll_offset(&self, view: ViewType) -> f32 {
        let is_home_searching =
            view == ViewType::Home && !self.catalog.search_query.trim().is_empty();
        self.navigation.scroll_offset(view, is_home_searching)
    }

    // ── 平台筛选与视图分布槽 ───────────────────────────────────────────────────

    pub fn toggle_platform(&mut self, id: PlatformId, cx: &mut Context<Self>) {
        self.platform_filter.toggle_platform(id);
        self.persist_platform_filter(cx);
        cx.notify();
    }

    pub fn set_selected_platforms(
        &mut self,
        selected: BTreeSet<PlatformId>,
        cx: &mut Context<Self>,
    ) {
        self.platform_filter.set_selected(selected);
        self.persist_platform_filter(cx);
        cx.notify();
    }

    pub fn reset_platform_filter(&mut self, cx: &mut Context<Self>) {
        self.platform_filter.reset();
        self.persist_platform_filter(cx);
        cx.emit(AppEvent::ResetPlatformFilter);
        cx.notify();
    }

    pub fn report_view_platform_counts(
        &mut self,
        view: ViewType,
        counts: Option<PlatformCounts>,
        cx: &mut Context<Self>,
    ) {
        let prev = self.platform_filter.view_platform_counts;
        self.platform_filter
            .report_view_counts(self.navigation.current_view, view, counts);
        if self.platform_filter.view_platform_counts != prev {
            cx.notify();
        }
    }

    pub fn confirm_platform_other_ids(&mut self, ids: &[String], cx: &mut Context<Self>) {
        if self.platform_filter.confirm_other_ids(ids) {
            cx.notify();
        }
    }

    /// 批量调用 `yezi-core` `get_platforms_lite` 为空平台未收录行回填平台，并写回 `resolved_other_ids` 与卡片缓存。
    pub fn lazy_backfill_platforms(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        self.lazy_backfill_platforms_then(summaries, force_refresh, cx, |_, _, _| {});
    }

    /// 与 [`Self::lazy_backfill_platforms`] 相同，并在回填完成后回传结果，供持有本地列表副本的视图
    /// （如 `Trends` / `Launchpad`）同步补丁；搜索世代已变时 `outcome.stale = true` 且不写回目录。
    pub fn lazy_backfill_platforms_then(
        &mut self,
        summaries: &[AppSummary],
        force_refresh: bool,
        cx: &mut Context<Self>,
        on_done: impl FnOnce(&mut Self, &PlatformBackfillOutcome, &mut Context<Self>) + 'static,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let targets = select_list_lite_targets(
            summaries,
            &self.platform_filter.resolved_other_ids,
            &self.platform_filter.inflight_backfill,
            LITE_TARGET_CAP,
        );
        if targets.is_empty() {
            return;
        }
        for t in &targets {
            self.platform_filter.inflight_backfill.insert(t.key.clone());
        }
        let seq = self.platform_filter.backfill_seq;
        let core = Arc::clone(&global.core);
        let claimed_keys: Vec<String> = targets.iter().map(|t| t.key.clone()).collect();

        spawn_core(
            cx,
            async move {
                let mut patched: HashMap<String, Vec<String>> = HashMap::new();
                let mut confirmed_empty: Vec<String> = Vec::new();
                for chunk in targets.chunks(LITE_BATCH_SIZE) {
                    let mut set = tokio::task::JoinSet::new();
                    for target in chunk {
                        let core_cloned = Arc::clone(&core);
                        let key = target.key.clone();
                        let lite_id = target.lite_id.clone();
                        set.spawn(async move {
                            let res = core_cloned
                                .detail()
                                .get_platforms_lite(&lite_id, force_refresh)
                                .await;
                            (key, res)
                        });
                    }
                    while let Some(joined) = set.join_next().await {
                        if let Ok((key, Ok(res))) = joined {
                            if !res.platforms.is_empty() {
                                patched.insert(key, res.platforms);
                            } else if res.is_stale != Some(true) {
                                confirmed_empty.push(key);
                            }
                        }
                    }
                }
                (claimed_keys, patched, confirmed_empty)
            },
            move |this, (claimed, patched, confirmed_empty), cx| {
                for key in claimed {
                    this.platform_filter.inflight_backfill.remove(&key);
                }
                if this.platform_filter.backfill_seq != seq {
                    let outcome = PlatformBackfillOutcome {
                        patched,
                        confirmed_other: confirmed_empty,
                        stale: true,
                    };
                    on_done(this, &outcome, cx);
                    return;
                }
                let mut changed = false;
                if !patched.is_empty() {
                    this.platform_filter
                        .clear_resolved_other_for_patched(patched.keys().cloned());
                    this.catalog.patch_platforms(&patched);
                    for (key, platforms) in &patched {
                        if let Some(entry) = this.library.installed_hydrated_by_id.get_mut(key) {
                            entry.core.platforms = platforms.clone();
                        }
                    }
                    changed = true;
                }
                if !confirmed_empty.is_empty()
                    && this.platform_filter.confirm_other_ids(&confirmed_empty)
                {
                    changed = true;
                }
                if changed {
                    this.platform_backfill_generation =
                        this.platform_backfill_generation.wrapping_add(1);
                    cx.notify();
                }
                let outcome = PlatformBackfillOutcome {
                    patched,
                    confirmed_other: confirmed_empty,
                    stale: false,
                };
                on_done(this, &outcome, cx);
            },
        )
        .detach();
    }

    // ── 目录与搜索隔离 ─────────────────────────────────────────────────────────

    pub fn set_search_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        let q: String = query.into();
        let prev_trimmed = self.catalog.search_query.trim().to_string();
        let next_trimmed = q.trim().to_string();
        if prev_trimmed != next_trimmed {
            let seq = self.search.begin_query(&q);
            if let Some(icon_store) = &self.icon_store {
                let sid = self.search.current_search_id.clone();
                icon_store.update(cx, |s, _| {
                    s.advance_search_gate(Some(sid));
                });
            }
            let _ = seq;
        }
        self.catalog.set_search_query(q);
        self.platform_filter.advance_backfill_seq();
        cx.notify();
    }

    pub fn set_search_local_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.search.is_searching_local = false;
        self.catalog.set_search_local_apps(apps);
        cx.notify();
    }

    /// 标题栏提交目录搜索：仅在搜索词变化时清空在线结果，并触发本地检索与 `Home` 路由。
    ///
    /// 同词重复提交（如回车确认已防抖生效的查询）保留已加载的在线结果；本地检索仍在进行时才重新发起。
    pub fn submit_catalog_search(&mut self, query: String, cx: &mut Context<Self>) {
        let trimmed = query.trim().to_string();
        let query_changed = self.catalog.search_query.trim() != trimmed;
        if query_changed && !self.catalog.online_apps.is_empty() {
            self.set_online_apps(Vec::new(), cx);
        }
        self.set_search_query(query, cx);
        if trimmed.is_empty() {
            return;
        }
        self.navigate(ViewType::Home, cx);
        if query_changed || self.search.is_searching_local {
            self.run_local_catalog_search(trimmed, cx);
        }
    }

    /// 本地目录检索；结果仅在搜索世代未变时落地，失败时解除「正在搜索本地」态并记录日志。
    fn run_local_catalog_search(&mut self, trimmed: String, cx: &mut Context<Self>) {
        self.search.is_searching_local = true;
        let seq = self.search.search_seq;
        let Some(global) = YeziGlobal::try_global(cx) else {
            // 无核心运行时（如纯前端测试）：从内存全量目录过滤作为本地兜底。
            let lower = trimmed.to_lowercase();
            let matched = self
                .catalog
                .full_catalog_apps
                .iter()
                .filter(|a| {
                    a.core.name.to_lowercase().contains(&lower)
                        || a.core.id.to_lowercase().contains(&lower)
                        || a.core.owner.to_lowercase().contains(&lower)
                        || a.core.description.to_lowercase().contains(&lower)
                })
                .cloned()
                .collect();
            self.set_search_local_apps(matched, cx);
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.catalog().search_apps(&trimmed, None, None).await },
            move |this, res, cx| {
                if this.search.search_seq != seq {
                    return;
                }
                match res {
                    Ok(apps) => this.set_search_local_apps(apps, cx),
                    Err(err) => {
                        log::warn!(target: "app", "Local catalog search failed: {err}");
                        this.search.is_searching_local = false;
                        cx.notify();
                    }
                }
            },
        )
        .detach();
    }

    /// 读取搜索历史的后台任务（无核心运行时返回 `None`）。
    pub fn search_history_future(
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Vec<String>> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move { load_search_history(&core) })
    }

    /// 记录一条搜索历史并返回最新历史列表的后台任务。
    pub fn record_search_query_future(
        query: String,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = Vec<String>> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().record_search_query(&query) {
                log::warn!(target: "app", "Failed to record search history: {err}");
            }
            load_search_history(&core)
        })
    }

    /// 删除单条搜索历史的后台任务。
    pub fn remove_search_query_future(
        query: String,
        cx: &App,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().remove_search_query(&query) {
                log::warn!(target: "app", "Failed to remove search history item: {err}");
            }
        })
    }

    /// 清空搜索历史的后台任务。
    pub fn clear_search_history_future(
        cx: &App,
    ) -> Option<impl std::future::Future<Output = ()> + Send + 'static> {
        let core = Arc::clone(&YeziGlobal::try_global(cx)?.core);
        Some(async move {
            if let Err(err) = core.social().clear_search_history() {
                log::warn!(target: "app", "Failed to clear search history: {err}");
            }
        })
    }

    pub fn clear_private_search_cache(&mut self) {
        self.search.clear_private_cache(&mut self.enrich_cache);
        self.starred_session.forget_private_queries();
    }

    pub fn set_online_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.catalog.set_online_apps(apps);
        cx.notify();
    }

    pub fn set_uncataloged_extra_apps(&mut self, apps: Vec<AppSummary>, cx: &mut Context<Self>) {
        self.catalog.uncataloged_extra_apps = apps;
        cx.notify();
    }

    pub fn mask_recent_views(&mut self, cx: &mut Context<Self>) {
        let now_sec = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(1);
        self.catalog
            .recent_views_mask
            .mark_cleared(&self.catalog.recently_viewed, now_sec);
        self.catalog.recently_viewed.clear();
        self.persist_recent_views_mask(cx);
        cx.notify();
    }

    pub fn unmask_recent_view(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(1);
        if self.catalog.recent_views_mask.unmask_app(app_id, now_ms) {
            self.persist_recent_views_mask(cx);
        }
    }

    /// 详情拉取落定后写透 `CatalogStore`、`PlatformFilterStore`、`LibraryStore` 与 `IconStore`。
    pub fn apply_detail_write_through(
        &mut self,
        detail: &yezi_core::models::AppDetail,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(&detail.core.id);
        if key.is_empty() {
            return;
        }
        self.catalog.patch_detail_summary(detail);
        if let Some(hydrated) = self.library.installed_hydrated_by_id.get_mut(&key) {
            hydrated.core = detail.core.clone();
        }
        if !detail.core.platforms.is_empty() {
            self.platform_filter
                .clear_resolved_other_for_patched([key.clone()]);
        } else if detail.is_stale != Some(true) {
            self.platform_filter
                .confirm_other_ids(std::slice::from_ref(&key));
        }
        if let Some(icon_store) = &self.icon_store {
            let raw_icon = detail.core.icon.trim();
            if !raw_icon.is_empty() {
                let path = PathBuf::from(raw_icon);
                if is_local_image_path(&path) {
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_hit(AdmitIconHitArgs::local(&key, path), cx);
                    });
                } else if is_remote_http_url(raw_icon) {
                    icon_store.update(cx, |s, cx| {
                        s.admit_icon_hit(AdmitIconHitArgs::remote(&key, raw_icon), cx);
                    });
                }
            }
        }
        cx.notify();
    }

    /// 同步重拉权威目录 `full_catalog_apps` 与 `custom_app_entries`，并重标最近浏览行。
    pub fn reload_catalog_and_custom(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        let seq = self.catalog_load_seq;
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move {
                let custom = core.custom().list_custom_apps(true).unwrap_or_default();
                let catalog = core
                    .catalog()
                    .search_apps("", None, None)
                    .await
                    .unwrap_or_default();
                (custom, catalog)
            },
            move |this, (custom_entries, catalog_apps), cx| {
                if this.catalog_load_seq != seq {
                    return;
                }
                this.library.set_custom_app_entries(custom_entries.clone());
                this.catalog
                    .sync_local_library_from_entries(&custom_entries);
                this.catalog.set_full_catalog_apps(catalog_apps);
                this.preheat_top_30_icons(cx);
                this.hydrate_missing_installed_platforms(cx);
                cx.notify();
            },
        )
        .detach();
    }

    pub fn reload_catalog_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.catalog_load_seq = self.catalog_load_seq.wrapping_add(1);
        let seq = self.catalog_load_seq;
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move { core.catalog().search_apps("", None, None).await },
            move |this, res, cx| {
                if this.catalog_load_seq != seq {
                    return;
                }
                if let Ok(next_apps) = res {
                    this.catalog.set_full_catalog_apps(next_apps);
                    this.preheat_top_30_icons(cx);
                    this.hydrate_missing_installed_platforms(cx);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    pub fn reload_custom_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        self.custom_reload_seq = self.custom_reload_seq.wrapping_add(1);
        let seq = self.custom_reload_seq;
        let core = Arc::clone(&global.core);

        spawn_core(
            cx,
            async move { core.custom().list_custom_apps(true) },
            move |this, res, cx| {
                if this.custom_reload_seq != seq {
                    return;
                }
                if let Ok(entries) = res {
                    this.library.set_custom_app_entries(entries.clone());
                    this.catalog.sync_local_library_from_entries(&entries);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    /// 记录一次应用浏览并在写入后刷新「最近浏览」（`RecentStrip`）。
    pub fn record_app_view(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let id = app_id.trim().to_string();
        if id.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move {
                if let Err(err) = core.social().record_app_view(&id) {
                    log::warn!(target: "app", "failed to record app view: {err}");
                }
                core.social().get_recently_viewed_apps().await
            },
            |this, res, cx| match res {
                Ok(items) => {
                    this.catalog.set_recently_viewed(items);
                    cx.notify();
                }
                Err(err) => log::warn!(target: "app", "failed to reload recent views: {err}"),
            },
        )
        .detach();
    }

    /// 冷启动即水合不在目录内的收藏 / 关注条目，使侧栏收藏计数无需先进入收藏页。
    pub fn hydrate_uncataloged_favorites(&mut self, cx: &mut Context<Self>) {
        use crate::views::favorites::uncataloged_join::{
            find_missing_uncataloged_ids, hydrate_uncataloged_union,
        };
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let catalog_apps = self.catalog.full_merged_catalog_apps.clone();
        let missing = find_missing_uncataloged_ids(
            &self.library.favorite_ids,
            &self.library.watched_ids,
            &catalog_apps,
        );
        if missing.is_empty() {
            return;
        }
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { hydrate_uncataloged_union(&core, missing, catalog_apps).await },
            |this, rows, cx| {
                if rows.is_empty() {
                    return;
                }
                let mut by_id: HashMap<String, AppSummary> = this
                    .catalog
                    .uncataloged_extra_apps
                    .iter()
                    .map(|a| (canonical_lookup_id(&a.core.id), a.clone()))
                    .collect();
                for row in rows {
                    by_id.insert(canonical_lookup_id(&row.core.id), row);
                }
                this.set_uncataloged_extra_apps(by_id.into_values().collect(), cx);
            },
        )
        .detach();
    }

    pub fn reload_recent_views(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.social().get_recently_viewed_apps().await },
            |this, res, cx| {
                if let Ok(items) = res {
                    this.catalog.set_recently_viewed(items);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn reload_after_data_import(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move {
                let settings = core.settings().get_settings().unwrap_or_default();
                let favorites = core.social().get_favorites().unwrap_or_default();
                let watched = core.social().get_watched_apps().unwrap_or_default();
                let custom = core.custom().list_custom_apps(true).unwrap_or_default();
                (settings, favorites, watched, custom)
            },
            |this, (settings, favorites, watched, custom), cx| {
                this.apply_persisted_settings_map(&settings, cx);
                this.library.set_favorites_from_raw(&favorites);
                this.library.set_watched_from_entries(&watched);
                this.library.set_custom_app_entries(custom.clone());
                this.catalog.sync_local_library_from_entries(&custom);
                cx.notify();
            },
        )
        .detach();
    }

    pub fn refresh_installed_apps(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.installer().get_installed_apps().await },
            |this, res, cx| {
                match res {
                    Ok(apps) => {
                        this.library.set_installed_apps(apps);
                        this.hydrate_missing_installed_platforms(cx);
                    }
                    Err(err) => {
                        this.library.installed_loaded = true;
                        this.library.install_load_error = Some(err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn refresh_cached_updates(&mut self, cx: &mut Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(rows) = global.core.updates().get_cached_updates() {
                self.library.updates = rows;
                cx.notify();
            }
        }
    }

    pub fn refresh_update_rules(&mut self, cx: &mut Context<Self>) {
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Ok(rules) = global.core.updates().get_update_rules() {
                self.library.update_rules = rules;
                cx.notify();
            }
        }
    }

    pub fn refresh_oauth_user(&mut self, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move { core.oauth().get_oauth_user().await },
            |this, res, cx| {
                this.library.oauth_user = res.ok().flatten();
                this.starred_session
                    .note_login(this.library.oauth_user.as_ref().map(|u| u.login.as_str()));
                if this.library.oauth_user.is_none() {
                    this.clear_private_search_cache();
                }
                cx.notify();
            },
        )
        .detach();
    }

    // ── 本地库与规则写操作（自动刷新全量目录与草稿并重标最近浏览） ───────────────────

    fn mutate_local_library<F>(
        &mut self,
        mutate: F,
        app_id_hint: Option<String>,
        cx: &mut Context<Self>,
    ) where
        F: FnOnce(&CoreRuntime) -> yezi_core::AppResult<()> + Send + 'static,
    {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        spawn_core(
            cx,
            async move {
                mutate(&core)?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((custom, catalog))
            },
            move |this, res, cx| {
                match res {
                    Ok((custom_entries, catalog_apps)) => {
                        this.library.set_custom_app_entries(custom_entries.clone());
                        this.catalog
                            .sync_local_library_from_entries(&custom_entries);
                        this.catalog.set_full_catalog_apps(catalog_apps);
                        this.hydrate_missing_installed_platforms(cx);
                        cx.emit(AppEvent::CustomAppsChanged {
                            app_id: app_id_hint,
                        });
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        this.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 快捷安装应用：执行 `install_app(..., allow_unverified=false)`，遇未校验资产时派发 `InstallConfirm` 安全门禁弹窗。
    pub fn quick_install(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.install_app_with_options(app_id, None, None, false, false, cx);
    }

    /// 通用安装/升级入口（支持指定资产、便携自定义目录、更新模式与未校验放行），保留完整门禁重试上下文。
    pub fn install_app_with_options(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        custom_install_dir: Option<PathBuf>,
        is_update: bool,
        allow_unverified: bool,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.installing_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let meta = self.resolve_download_meta(&key, app_id);
        let mode = if is_update {
            crate::stores::DownloadTaskMode::Update
        } else {
            crate::stores::DownloadTaskMode::Install
        };
        self.downloads.begin_task(
            app_id,
            mode,
            asset_name.as_deref(),
            custom_install_dir.clone(),
            meta,
        );
        self.library.installing_app_ids.insert(key.clone());
        cx.notify();

        let id_owned = app_id.to_string();
        let asset_for_core = asset_name.clone();
        let dir_for_core = custom_install_dir.clone();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .install_app(
                        &id_owned,
                        asset_for_core.as_deref(),
                        dir_for_core.as_deref(),
                        allow_unverified,
                    )
                    .await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let cached = if res.is_ok() && is_update {
                    core.updates().get_cached_updates().ok()
                } else {
                    None
                };
                (id_owned, key, app_name, res, installed, cached)
            },
            move |this, (raw_id, key, name, res, installed_opt, cached_opt), cx| {
                this.library.installing_app_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok(_) => {
                        this.downloads.mark_install_succeeded(&raw_id);
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                            this.hydrate_missing_installed_platforms(cx);
                        }
                        if is_update {
                            if let Some(cached) = cached_opt {
                                this.library.updates = cached;
                            } else {
                                this.library.remove_updates_for(&raw_id);
                            }
                            cx.emit(AppEvent::detail_cache_invalidate(raw_id));
                        }
                        let toast_key = if is_update {
                            "toast.update_success"
                        } else {
                            "toast.install_success"
                        };
                        let msg = t_args(locale, toast_key, &[("name", name.as_str())]);
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                    }
                    Err(yezi_core::AppError::UnverifiedChecksum {
                        app_id,
                        asset_name: returned_asset,
                    }) => {
                        // 门禁确认后会以新任务重试；挂起期间不保留活跃任务以免卡片锁死。
                        this.downloads.remove_task(&raw_id);
                        let preserved_asset = (!returned_asset.is_empty())
                            .then_some(returned_asset)
                            .or(asset_name);
                        this.open_modal(
                            OpenModal::InstallConfirm(InstallConfirmRequest {
                                app_id,
                                kind: InstallConfirmKind::UnverifiedAsset {
                                    asset_name: preserved_asset,
                                    custom_install_dir,
                                    is_update,
                                },
                            }),
                            cx,
                        );
                    }
                    Err(err) => {
                        let outcome = this.downloads.mark_error(&raw_id, err.to_string());
                        if !outcome.is_user_cancel() {
                            let toast_key = if is_update {
                                "toast.update_failed"
                            } else {
                                "toast.install_failed"
                            };
                            let msg =
                                t_args(locale, toast_key, &[("error", err.to_string().as_str())]);
                            this.push_toast_internal(msg, NoticeTone::Error, cx);
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 仅下载指定构建资产到本地下载目录（不执行安装），与 `DownloadStore` 双向同步进度。
    pub fn download_asset_only(
        &mut self,
        app_id: &str,
        asset_name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let meta = self.resolve_download_meta(&key, app_id);
        self.downloads.begin_task(
            app_id,
            crate::stores::DownloadTaskMode::DownloadOnly,
            asset_name.as_deref(),
            None,
            meta,
        );
        cx.notify();

        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .download_asset(&id_owned, asset_name.as_deref())
                    .await;
                (id_owned, res)
            },
            |this, (raw_id, res), cx| {
                match res {
                    Ok(dl) => {
                        this.downloads.mark_completed(&raw_id, &dl);
                    }
                    Err(err) => {
                        this.downloads.mark_error(&raw_id, err.to_string());
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 启动已纳管应用，失败时弹出 Toast。
    pub fn launch_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move { core.installer().launch_app(&id_owned).await },
            |this, res, cx| {
                if let Err(err) = res {
                    let locale = Locale::current(cx);
                    let msg = t_args(
                        locale,
                        "toast.launch_failed",
                        &[("error", err.to_string().as_str())],
                    );
                    this.push_toast_internal(msg, NoticeTone::Error, cx);
                }
            },
        )
        .detach();
    }

    /// 将未收录应用一键「移入收录」存为草稿，并防重入、提示成功/失败。
    pub fn move_in_to_draft(&mut self, app: AppSummary, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(&app.core.id);
        if key.is_empty() || self.library.moved_in_ids.contains(&key) {
            return;
        }
        if let Some(forge) = app
            .core
            .forge
            .as_deref()
            .map(|f| f.trim().to_ascii_lowercase())
            .filter(|f| !f.is_empty() && f != "github")
        {
            let msg = t_args(
                Locale::current(cx),
                "custom.move_in_forge_unsupported",
                &[("forge", forge.as_str())],
            );
            self.push_toast_internal(msg, NoticeTone::Error, cx);
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.library.note_optimistic_move_in(&key);
        cx.notify();

        spawn_core(
            cx,
            async move {
                let mut effective = app;
                let lic = effective.core.license.trim();
                let lic_placeholder = lic.is_empty()
                    || lic.eq_ignore_ascii_case("opensource")
                    || lic.eq_ignore_ascii_case("unknown");
                if lic_placeholder {
                    if let Ok(detail) = core
                        .detail()
                        .get_app_details(&effective.core.id, false)
                        .await
                    {
                        if !detail.core.description.trim().is_empty()
                            && effective.core.description.trim().is_empty()
                        {
                            effective.core.description = detail.core.description;
                        }
                        if detail.core.description_en.is_some() {
                            effective.core.description_en = detail.core.description_en;
                        }
                        if !detail.core.license.trim().is_empty() {
                            effective.core.license = detail.core.license;
                        }
                        if detail.core.homepage.is_some() {
                            effective.core.homepage = detail.core.homepage;
                        }
                        if !detail.core.platforms.is_empty() {
                            effective.core.platforms = detail.core.platforms;
                        }
                        if !detail.core.latest_version.trim().is_empty() {
                            effective.core.latest_version = detail.core.latest_version;
                        }
                    }
                }
                let owner = if effective.core.owner.trim().is_empty() {
                    effective
                        .core
                        .id
                        .split('/')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_string()
                } else {
                    effective.core.owner.trim().to_string()
                };
                let repo = if effective.core.repo.trim().is_empty() {
                    effective
                        .core
                        .id
                        .split('/')
                        .nth(1)
                        .unwrap_or(effective.core.name.as_str())
                        .trim()
                        .to_string()
                } else {
                    effective.core.repo.trim().to_string()
                };
                let id = format!("{}/{}", owner.to_lowercase(), repo.to_lowercase());
                let cat = if yezi_core::db::custom_apps::OFFICIAL_CATEGORIES
                    .contains(&effective.core.category.trim().to_ascii_lowercase().as_str())
                {
                    effective.core.category.trim().to_ascii_lowercase()
                } else {
                    "dev".to_string()
                };
                let item = CatalogItem {
                    id: id.clone(),
                    name: if effective.core.name.trim().is_empty() {
                        repo.clone()
                    } else {
                        effective.core.name.clone()
                    },
                    owner: owner.clone(),
                    repo: repo.clone(),
                    icon: String::new(),
                    icon_bg: if effective.core.icon_bg.trim().is_empty() {
                        crate::theme::DEFAULT_ICON_BG.to_string()
                    } else {
                        effective.core.icon_bg.clone()
                    },
                    description: if effective.core.description.trim().is_empty() {
                        id.clone()
                    } else {
                        effective.core.description.clone()
                    },
                    description_en: effective.core.description_en.clone(),
                    category: cat,
                    category_name: effective.core.category_name.clone(),
                    aliases: vec![repo.to_lowercase()],
                    alternatives: effective.core.alternatives.clone(),
                    default_version: if effective.core.latest_version.trim().is_empty() {
                        "v0.1.0".to_string()
                    } else {
                        effective.core.latest_version.clone()
                    },
                    added_at: effective.core.added_at.clone(),
                    license: if effective.core.license.trim().is_empty() {
                        "OpenSource".to_string()
                    } else {
                        effective.core.license.clone()
                    },
                    stars: effective.core.stars,
                    forks: effective.core.forks,
                    is_verified: false,
                    homepage: Some(
                        effective
                            .core
                            .homepage
                            .clone()
                            .filter(|h| !h.trim().is_empty())
                            .unwrap_or_else(|| format!("https://github.com/{owner}/{repo}")),
                    ),
                    install_dirs: Vec::new(),
                    search_subdirs: Vec::new(),
                    publishers: vec![owner],
                    platforms: effective.core.platforms.clone(),
                    identifiers: HashMap::new(),
                };
                core.custom().save_custom_app(item)?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id, custom, catalog))
            },
            move |this, res, cx| {
                this.library.moved_in_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok((id, custom_entries, catalog_apps)) => {
                        this.library.set_custom_app_entries(custom_entries.clone());
                        this.catalog
                            .sync_local_library_from_entries(&custom_entries);
                        this.catalog.set_full_catalog_apps(catalog_apps);
                        this.hydrate_missing_installed_platforms(cx);
                        let msg = t_args(locale, "custom.moved_in", &[("id", id.as_str())]);
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                        cx.emit(AppEvent::CustomAppsChanged { app_id: Some(id) });
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        let msg = t_args(
                            locale,
                            "custom.move_in_failed",
                            &[("error", err.to_string().as_str())],
                        );
                        this.push_toast_internal(msg, NoticeTone::Error, cx);
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn save_custom_app(&mut self, item: CatalogItem, cx: &mut Context<Self>) {
        let hint = Some(item.id.clone());
        self.mutate_local_library(
            move |core| {
                core.custom().save_custom_app(item)?;
                Ok(())
            },
            hint,
            cx,
        );
    }

    pub fn collect_local_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().collect_local_app(&id_owned)?;
                Ok(())
            },
            Some(id.to_string()),
            cx,
        );
    }

    pub fn revert_collected_to_draft(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().revert_collected_to_draft(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn mark_custom_submitted(&mut self, id: &str, pr_url: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        let url_owned = pr_url.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().mark_submitted(&id_owned, &url_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn withdraw_submitted(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().withdraw_submitted(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    pub fn delete_custom_app(&mut self, id: &str, cx: &mut Context<Self>) {
        let id_owned = id.to_string();
        self.mutate_local_library(
            move |core| {
                core.custom().delete_custom_app(&id_owned)?;
                Ok(())
            },
            None,
            cx,
        );
    }

    /// 切换应用隐藏规则，成功后自动刷新更新列表、全量目录与本地库并重标最近浏览。
    pub fn set_app_hidden(
        &mut self,
        app_id: &str,
        is_hidden: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let core = Arc::clone(&global.core);
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                core.updates().set_app_hidden(&id_owned, is_hidden)?;
                let rules = core.updates().get_update_rules()?;
                let updates = core.updates().get_cached_updates()?;
                let custom = core.custom().list_custom_apps(true)?;
                let catalog = core.catalog().search_apps("", None, None).await?;
                Ok::<_, yezi_core::AppError>((id_owned, rules, updates, custom, catalog))
            },
            move |this, res, cx| {
                match res {
                    Ok((id, rules, updates, custom, catalog)) => {
                        this.library.update_rules = rules;
                        this.library.updates = updates;
                        this.library.set_custom_app_entries(custom.clone());
                        this.catalog.sync_local_library_from_entries(&custom);
                        this.catalog.set_full_catalog_apps(catalog);
                        this.hydrate_missing_installed_platforms(cx);
                        if !silent_toast {
                            let locale = Locale::current(cx);
                            let key = if is_hidden {
                                "toast.rule_hidden"
                            } else {
                                "toast.rule_unhidden"
                            };
                            this.push_toast_internal(
                                t_args(locale, key, &[("id", id.as_str())]),
                                NoticeTone::Success,
                                cx,
                            );
                        }
                        cx.emit(AppEvent::CatalogSynced);
                    }
                    Err(err) => {
                        if !silent_toast {
                            this.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 切换收藏状态：严格仅在后端成功后更新内存集合（失败回滚/保持原态并按需提示）。
    pub fn toggle_favorite(&mut self, app_id: &str, silent: bool, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        match global.core.social().toggle_favorite(&key) {
            Ok(added) => {
                if added {
                    self.library.favorite_ids.insert(key);
                } else {
                    self.library.favorite_ids.remove(&key);
                }
                cx.notify();
            }
            Err(err) => {
                if !silent {
                    let locale = Locale::current(cx);
                    let msg = t_args(
                        locale,
                        "toast.favorite_failed",
                        &[("error", err.to_string().as_str())],
                    );
                    self.push_toast_internal(msg, NoticeTone::Error, cx);
                }
            }
        }
    }

    /// 切换关注状态：成功后更新 `watched_ids` 并按需清理待处理通知。
    pub fn toggle_watch(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let is_watched = self.library.watched_ids.contains(&key);
        let res = if is_watched {
            global.core.social().unwatch_app(&key)
        } else {
            global.core.social().watch_app(&key)
        };
        match res {
            Ok(_) => {
                if is_watched {
                    self.library.watched_ids.remove(&key);
                    self.library
                        .watch_notifications
                        .retain(|n| canonical_lookup_id(&n.app_id) != key);
                } else {
                    self.library.watched_ids.insert(key);
                }
                cx.notify();
            }
            Err(err) => {
                let locale = Locale::current(cx);
                let msg = t_args(
                    locale,
                    "toast.watch_failed",
                    &[("error", err.to_string().as_str())],
                );
                self.push_toast_internal(msg, NoticeTone::Error, cx);
            }
        }
    }

    // ── 我的应用：更新检查、下载取消、卸载/纳管、版本探测与规则变更 ─────────────────

    fn installed_display_name(&self, app_id: &str) -> String {
        let key = canonical_lookup_id(app_id);
        self.catalog
            .full_merged_catalog_apps
            .iter()
            .find(|a| canonical_lookup_id(&a.core.id) == key)
            .map(|a| a.core.name.clone())
            .or_else(|| {
                self.library
                    .installed_apps
                    .iter()
                    .find(|i| canonical_lookup_id(&i.app_id) == key)
                    .map(|i| i.app_name.clone())
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| app_id.to_string())
    }

    /// 联网检查全部已装应用更新，并同步重读本地已装列表；完成 Toast 严格使用当前平台+非锁定+非隐藏口径。
    pub fn check_for_updates_and_refresh(&mut self, cx: &mut Context<Self>) {
        if self.library.is_checking_updates {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.library.is_checking_updates = true;
        self.library.update_check_progress = Some(yezi_core::events::UpdateCheckProgress {
            checked: 0,
            total: 0,
            app_id: String::new(),
            app_name: String::new(),
        });
        cx.notify();

        spawn_core(
            cx,
            async move {
                let installer = core.installer();
                let updates = core.updates();
                let (installed_res, check_res) = tokio::join!(
                    installer.get_installed_apps(),
                    updates.check_for_updates(true),
                );
                let cached = updates.get_cached_updates().ok();
                let rules = updates.get_update_rules().ok();
                (installed_res, check_res, cached, rules)
            },
            |this, (installed_res, check_res, cached_opt, rules_opt), cx| {
                this.library.is_checking_updates = false;
                this.library.update_check_progress = None;
                if let Ok(apps) = installed_res {
                    this.library.set_installed_apps(apps);
                    this.hydrate_missing_installed_platforms(cx);
                }
                if let Some(rules) = rules_opt {
                    this.library.update_rules = rules;
                }
                let locale = Locale::current(cx);
                match check_res {
                    Ok(fresh) => {
                        this.library.updates = cached_opt.unwrap_or(fresh);
                        let visible_count = this.sidebar_updates_count();
                        if visible_count == 0 {
                            this.push_toast_internal(
                                t(locale, "toast.all_latest"),
                                NoticeTone::Success,
                                cx,
                            );
                        } else {
                            let count_str = visible_count.to_string();
                            this.push_toast_internal(
                                t_args(locale, "toast.updates_found", &[("count", &count_str)]),
                                NoticeTone::Info,
                                cx,
                            );
                        }
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.check_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 单个已装应用执行升级（复用 `InstallConfirm` 无校验资产门禁）。
    pub fn apply_update(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.installing_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let meta = self.resolve_download_meta(&key, app_id);
        self.downloads.begin_task(
            app_id,
            crate::stores::DownloadTaskMode::Update,
            None,
            None,
            meta,
        );
        self.library.installing_app_ids.insert(key.clone());
        cx.notify();

        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .install_app(&id_owned, None, None, false)
                    .await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let cached = core.updates().get_cached_updates().ok();
                (id_owned, key, app_name, res, installed, cached)
            },
            move |this, (raw_id, key, name, res, installed_opt, cached_opt), cx| {
                this.library.installing_app_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok(_) => {
                        this.downloads.mark_install_succeeded(&raw_id);
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                            this.hydrate_missing_installed_platforms(cx);
                        }
                        if let Some(cached) = cached_opt {
                            this.library.updates = cached;
                        } else {
                            this.library.remove_updates_for(&raw_id);
                        }
                        cx.emit(AppEvent::detail_cache_invalidate(raw_id));
                        this.push_toast_internal(
                            t_args(locale, "toast.update_success", &[("name", name.as_str())]),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Err(yezi_core::AppError::UnverifiedChecksum { app_id, asset_name }) => {
                        this.downloads.remove_task(&raw_id);
                        this.open_modal(
                            OpenModal::InstallConfirm(InstallConfirmRequest {
                                app_id,
                                kind: InstallConfirmKind::UnverifiedAsset {
                                    asset_name: (!asset_name.is_empty()).then_some(asset_name),
                                    custom_install_dir: None,
                                    is_update: true,
                                },
                            }),
                            cx,
                        );
                    }
                    Err(err) => {
                        let outcome = this.downloads.mark_error(&raw_id, err.to_string());
                        if !outcome.is_user_cancel() {
                            this.push_toast_internal(
                                t_args(
                                    locale,
                                    "toast.update_failed",
                                    &[("error", err.to_string().as_str())],
                                ),
                                NoticeTone::Error,
                                cx,
                            );
                        }
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    /// 批量更新给定可更新列表（排除已锁定/已隐藏/跨平台项）。
    pub fn batch_update_all(&mut self, targets: Vec<UpdateItem>, cx: &mut Context<Self>) {
        if self.library.is_updating_all || targets.is_empty() {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.batch_update_seq = self.batch_update_seq.wrapping_add(1);
        let seq = self.batch_update_seq;
        self.library.is_updating_all = true;
        for u in &targets {
            let k = canonical_lookup_id(&u.app_id);
            let meta = self.resolve_download_meta(&k, &u.app_id);
            self.downloads.begin_task(
                &u.app_id,
                crate::stores::DownloadTaskMode::Update,
                None,
                None,
                meta,
            );
            if !k.is_empty() {
                self.library.installing_app_ids.insert(k);
            }
        }
        cx.notify();

        spawn_core(
            cx,
            async move {
                let mut success_count = 0usize;
                let mut fail_count = 0usize;
                let mut unverified: Vec<(String, String)> = Vec::new();
                let mut outcomes: Vec<(String, BatchItemOutcome)> = Vec::new();
                for item in &targets {
                    match core
                        .installer()
                        .install_app(&item.app_id, None, None, false)
                        .await
                    {
                        Ok(_) => {
                            success_count += 1;
                            outcomes.push((item.app_id.clone(), BatchItemOutcome::Succeeded));
                        }
                        Err(yezi_core::AppError::UnverifiedChecksum { app_id, asset_name }) => {
                            let message = yezi_core::AppError::unverified_checksum(
                                app_id.clone(),
                                asset_name.clone(),
                            )
                            .to_string();
                            outcomes
                                .push((item.app_id.clone(), BatchItemOutcome::Unverified(message)));
                            unverified.push((app_id, asset_name));
                            fail_count += 1;
                        }
                        Err(err) => {
                            outcomes.push((
                                item.app_id.clone(),
                                BatchItemOutcome::Failed(err.to_string()),
                            ));
                            fail_count += 1;
                        }
                    }
                }
                let installed = core.installer().get_installed_apps().await.ok();
                let cached = core.updates().get_cached_updates().ok();
                (
                    targets,
                    success_count,
                    fail_count,
                    unverified,
                    outcomes,
                    installed,
                    cached,
                )
            },
            move |this,
                  (
                targets,
                ok_count,
                fail_count,
                unverified,
                outcomes,
                installed_opt,
                cached_opt,
            ),
                  cx| {
                if this.batch_update_seq != seq {
                    return;
                }
                this.library.is_updating_all = false;
                for u in &targets {
                    this.library
                        .installing_app_ids
                        .remove(&canonical_lookup_id(&u.app_id));
                }
                let gate_app_id = unverified.first().map(|(id, _)| canonical_lookup_id(id));
                let mut user_cancelled = 0usize;
                for (app_id, outcome) in outcomes {
                    match outcome {
                        BatchItemOutcome::Succeeded => {
                            this.downloads.mark_install_succeeded(&app_id)
                        }
                        // 首个未校验项交由门禁弹窗重试，其余未校验项按失败收尾。
                        BatchItemOutcome::Unverified(_)
                            if gate_app_id.as_deref()
                                == Some(canonical_lookup_id(&app_id).as_str()) =>
                        {
                            this.downloads.remove_task(&app_id);
                        }
                        BatchItemOutcome::Unverified(message)
                        | BatchItemOutcome::Failed(message) => {
                            if this.downloads.mark_error(&app_id, message).is_user_cancel() {
                                user_cancelled += 1;
                            }
                        }
                    }
                }
                let fail_count = fail_count.saturating_sub(user_cancelled);
                if let Some(apps) = installed_opt {
                    this.library.set_installed_apps(apps);
                    this.hydrate_missing_installed_platforms(cx);
                }
                if let Some(cached) = cached_opt {
                    this.library.updates = cached;
                }
                let locale = Locale::current(cx);
                if fail_count == 0 {
                    let count_str = ok_count.to_string();
                    this.push_toast_internal(
                        t_args(
                            locale,
                            "toast.batch_update_success",
                            &[("count", &count_str)],
                        ),
                        NoticeTone::Success,
                        cx,
                    );
                } else {
                    let s = ok_count.to_string();
                    let f = fail_count.to_string();
                    this.push_toast_internal(
                        t_args(
                            locale,
                            "toast.batch_update_partial",
                            &[("success", &s), ("fail", &f)],
                        ),
                        NoticeTone::Warning,
                        cx,
                    );
                    if let Some((app_id, asset_name)) = unverified.into_iter().next() {
                        this.open_modal(
                            OpenModal::InstallConfirm(InstallConfirmRequest {
                                app_id,
                                kind: InstallConfirmKind::UnverifiedAsset {
                                    asset_name: (!asset_name.is_empty()).then_some(asset_name),
                                    custom_install_dir: None,
                                    is_update: true,
                                },
                            }),
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn cancel_download(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.downloads.set_cancelling(app_id, true);
        cx.notify();
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Err(err) = global.core.installer().cancel_download(app_id) {
                self.downloads.set_cancelling(app_id, false);
                self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                cx.notify();
            }
        }
    }

    pub fn dismiss_download_task(&mut self, app_id: &str, cx: &mut Context<Self>) {
        self.downloads.dismiss_task(app_id);
        cx.notify();
    }

    pub fn clear_finished_downloads(&mut self, cx: &mut Context<Self>) {
        self.downloads.clear_finished();
        cx.notify();
    }

    pub fn retry_download_task(
        &mut self,
        task: crate::stores::DownloadTaskItem,
        cx: &mut Context<Self>,
    ) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let asset_name = (!task.asset_name.trim().is_empty()).then(|| task.asset_name.clone());
        let raw_id = task.raw_app_id.clone();
        let meta = crate::stores::DownloadTaskMeta {
            app_name: task.app_name.clone(),
            icon: task.icon.clone(),
            icon_bg: task.icon_bg.clone(),
        };
        match task.mode {
            crate::stores::DownloadTaskMode::DownloadOnly => {
                self.downloads.begin_task(
                    &raw_id,
                    crate::stores::DownloadTaskMode::DownloadOnly,
                    asset_name.as_deref(),
                    None,
                    meta,
                );
                cx.notify();
                spawn_core(
                    cx,
                    async move {
                        core.installer()
                            .download_asset(&raw_id, asset_name.as_deref())
                            .await
                    },
                    move |this, res, cx| {
                        match res {
                            Ok(dl) => this.downloads.mark_completed(&task.raw_app_id, &dl),
                            Err(err) => {
                                this.downloads.mark_error(&task.raw_app_id, err.to_string());
                            }
                        }
                        cx.notify();
                    },
                )
                .detach();
            }
            crate::stores::DownloadTaskMode::Update => self.apply_update(&raw_id, cx),
            crate::stores::DownloadTaskMode::Install => self.quick_install(&raw_id, cx),
        }
    }

    pub fn uninstall_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() || self.library.uninstalling_app_ids.contains(&key) {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        self.library.uninstalling_app_ids.insert(key.clone());
        cx.notify();
        let id_owned = app_id.to_string();
        spawn_core(
            cx,
            async move {
                let res = core.installer().uninstall_app(&id_owned).await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let cached = core.updates().get_cached_updates().ok();
                (id_owned, key, app_name, res, installed, cached)
            },
            |this, (raw_id, key, name, res, installed_opt, cached_opt), cx| {
                this.library.uninstalling_app_ids.remove(&key);
                let locale = Locale::current(cx);
                match res {
                    Ok(true) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        } else {
                            this.library
                                .installed_apps
                                .retain(|a| canonical_lookup_id(&a.app_id) != key);
                        }
                        if let Some(cached) = cached_opt {
                            this.library.updates = cached;
                        } else {
                            this.library.remove_updates_for(&raw_id);
                        }
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.uninstall_success",
                                &[("name", name.as_str())],
                            ),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Ok(false) => {
                        this.push_toast_internal(
                            t(locale, "toast.uninstall_cancelled"),
                            NoticeTone::Info,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.uninstall_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn unmanage_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let locale = Locale::current(cx);
        match global.core.installer().unmanage_app(app_id) {
            Ok(_) => {
                self.library
                    .installed_apps
                    .retain(|a| canonical_lookup_id(&a.app_id) != key);
                self.library.remove_updates_for(app_id);
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.unmanage_success",
                        &[("name", app_name.as_str())],
                    ),
                    NoticeTone::Success,
                    cx,
                );
                cx.notify();
            }
            Err(err) => {
                self.push_toast_internal(
                    t_args(
                        locale,
                        "toast.uninstall_failed",
                        &[("error", err.to_string().as_str())],
                    ),
                    NoticeTone::Error,
                    cx,
                );
            }
        }
    }

    pub fn probe_app_version(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        let key = canonical_lookup_id(app_id);
        spawn_core(
            cx,
            async move {
                let res = core.installer().probe_app_version(&id_owned).await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let updates = if res.is_ok() {
                    core.updates().check_for_updates(false).await.ok()
                } else {
                    None
                };
                (key, app_name, res, installed, updates)
            },
            |this, (_key, name, res, installed_opt, updates_opt), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(ver) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        }
                        if let Some(updates) = updates_opt {
                            this.library.updates = updates;
                        }
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_success",
                                &[("name", name.as_str()), ("version", ver.as_str())],
                            ),
                            NoticeTone::Success,
                            cx,
                        );
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.probe_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_version(&mut self, app_id: &str, version: &str, cx: &mut Context<Self>) {
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        let app_name = self.installed_display_name(app_id);
        let id_owned = app_id.to_string();
        let ver_owned = version.to_string();
        spawn_core(
            cx,
            async move {
                let res = core
                    .installer()
                    .set_app_version(&id_owned, &ver_owned)
                    .await;
                let installed = if res.is_ok() {
                    core.installer().get_installed_apps().await.ok()
                } else {
                    None
                };
                let updates = if res.is_ok() {
                    core.updates().check_for_updates(false).await.ok()
                } else {
                    None
                };
                (app_name, res, installed, updates)
            },
            |this, (name, res, installed_opt, updates_opt), cx| {
                let locale = Locale::current(cx);
                match res {
                    Ok(saved) => {
                        if let Some(apps) = installed_opt {
                            this.library.set_installed_apps(apps);
                        }
                        if let Some(updates) = updates_opt {
                            this.library.updates = updates;
                        }
                        let msg = if saved.trim().is_empty() {
                            t_args(
                                locale,
                                "toast.clear_version_success",
                                &[("name", name.as_str())],
                            )
                        } else {
                            t_args(
                                locale,
                                "toast.set_version_success",
                                &[("name", name.as_str()), ("version", saved.as_str())],
                            )
                        };
                        this.push_toast_internal(msg, NoticeTone::Success, cx);
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "toast.set_version_failed",
                                &[("name", name.as_str()), ("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    pub fn set_app_frozen(
        &mut self,
        app_id: &str,
        is_frozen: bool,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_frozen(app_id, is_frozen) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.updates = cached;
                }
                if !silent_toast {
                    let key = if is_frozen {
                        "toast.rule_locked"
                    } else {
                        "toast.rule_unlocked"
                    };
                    self.push_toast_internal(
                        t_args(locale, key, &[("id", app_id)]),
                        NoticeTone::Success,
                        cx,
                    );
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }

    pub fn set_app_skip_version(
        &mut self,
        app_id: &str,
        version: Option<&str>,
        silent_toast: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return;
        };
        let locale = Locale::current(cx);
        match global.core.updates().set_app_skip_version(app_id, version) {
            Ok(_) => {
                if let Ok(rules) = global.core.updates().get_update_rules() {
                    self.library.update_rules = rules;
                }
                if let Ok(cached) = global.core.updates().get_cached_updates() {
                    self.library.updates = cached;
                }
                if !silent_toast {
                    let msg = match version {
                        Some(v) => t_args(
                            locale,
                            "toast.skip_version",
                            &[("id", app_id), ("version", v)],
                        ),
                        None => t_args(locale, "toast.restore_rules", &[("id", app_id)]),
                    };
                    self.push_toast_internal(msg, NoticeTone::Success, cx);
                }
                cx.notify();
            }
            Err(err) => {
                if !silent_toast {
                    self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                }
            }
        }
    }

    // ── 收藏 / 关注：未收录批量水合、提醒确认与刷新 ──────────────────────────

    pub fn dismiss_watch_notification(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let key = canonical_lookup_id(app_id);
        if key.is_empty() {
            return;
        }
        if let Some(global) = YeziGlobal::try_global(cx) {
            if let Err(err) = global.core.social().dismiss_watch_notification(app_id) {
                self.push_toast_internal(err.to_string(), NoticeTone::Error, cx);
                return;
            }
            if let Ok(dismissed) = global.core.social().get_dismissed_watch_notifications() {
                self.library.dismissed_watches = dismissed;
            }
        }
        self.library
            .watch_notifications
            .retain(|n| canonical_lookup_id(&n.app_id) != key);
        cx.notify();
    }

    pub fn refresh_watched_updates(&mut self, cx: &mut Context<Self>) {
        if self.is_refreshing_watched {
            return;
        }
        let Some(core) = YeziGlobal::try_global(cx).map(|g| Arc::clone(&g.core)) else {
            return;
        };
        self.is_refreshing_watched = true;
        cx.notify();

        spawn_core(
            cx,
            async move { core.social().check_watched_updates(true).await },
            |this, res, cx| {
                this.is_refreshing_watched = false;
                let locale = Locale::current(cx);
                match res {
                    Ok(pending) => {
                        this.library.merge_watch_notifications(pending);
                    }
                    Err(err) => {
                        this.push_toast_internal(
                            t_args(
                                locale,
                                "favorites.refresh_watched_failed",
                                &[("error", err.to_string().as_str())],
                            ),
                            NoticeTone::Error,
                            cx,
                        );
                    }
                }
                cx.notify();
            },
        )
        .detach();
    }

    // ── 设置持久化（失败原地回滚并反馈） ──────────────────────────────────────

    /// 持久化单个设置项并即时应用全局外观/语言/缩放/目录开关；失败时回滚原值并提示。
    pub fn save_setting(
        &mut self,
        key: &str,
        value: &str,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(global) = YeziGlobal::try_global(cx) else {
            return Err("CoreRuntime unavailable".to_string());
        };
        let core = Arc::clone(&global.core);
        if let Err(err) = core.settings().save_setting(key, value) {
            let msg = err.to_string();
            let locale = Locale::current(cx);
            self.push_toast_internal(
                t_args(
                    locale,
                    "settings.persist_failed",
                    &[("error", msg.as_str())],
                ),
                NoticeTone::Error,
                cx,
            );
            return Err(msg);
        }
        if let Ok(map) = core.settings().get_settings() {
            self.library.apply_persisted_settings(&map);
        }
        self.catalog
            .set_show_custom(self.library.settings.show_custom);
        Locale::set(cx, self.library.settings.language);
        if YeziTheme::try_global(cx).is_some() {
            match window {
                Some(win) => {
                    set_theme_preference(self.library.settings.theme, Some(win), cx);
                    set_ui_scale(self.library.settings.ui_scale, Some(win), cx);
                    set_font_scale(self.library.settings.font_scale, Some(win), cx);
                }
                None => {
                    set_theme_preference(self.library.settings.theme, None, cx);
                    set_ui_scale(self.library.settings.ui_scale, None, cx);
                    set_font_scale(self.library.settings.font_scale, None, cx);
                }
            }
        }
        if key == "enable_local_affinity" || key == "enable_github_affinity" {
            cx.emit(AppEvent::AffinityUpdated);
        }
        cx.notify();
        Ok(())
    }

    // ── 派生选择器（委托 `selectors.rs`，全站同源闭合） ────────────────────────

    pub fn full_merged_catalog_apps(&self) -> &[AppSummary] {
        &self.catalog.full_merged_catalog_apps
    }

    pub fn catalog_platform_filtered_apps(&self) -> Vec<AppSummary> {
        select_platform_filtered_apps(
            &self.catalog.full_merged_catalog_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn search_merged_apps(&self) -> Vec<AppSummary> {
        self.catalog.search_merged_apps()
    }

    pub fn search_platform_filtered_apps(&self) -> Vec<AppSummary> {
        let merged = self.catalog.search_merged_apps();
        select_platform_filtered_apps(
            &merged,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn annotated_online_apps(&self) -> Vec<AppSummary> {
        crate::stores::selectors::annotate_online_cataloged(
            &self.catalog.online_apps,
            &self.catalog.full_merged_catalog_apps,
            &self.catalog.local_library_summaries,
        )
    }

    pub fn platform_filtered_online_apps(&self) -> Vec<AppSummary> {
        let annotated = self.annotated_online_apps();
        select_platform_filtered_apps(
            &annotated,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn platform_filtered_recent_apps(&self) -> Vec<AppSummary> {
        let summaries = self.catalog.recently_viewed_summaries();
        select_platform_filtered_apps(
            &summaries,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn favorites_view_apps(&self) -> Vec<AppSummary> {
        let catalog_filtered = self.catalog_platform_filtered_apps();
        select_favorites_view_apps(
            &catalog_filtered,
            &self.catalog.uncataloged_extra_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn apps_by_id(&self) -> HashMap<String, AppSummary> {
        build_apps_by_id(&self.catalog.full_merged_catalog_apps)
    }

    pub fn filtered_installed_apps(&self) -> Vec<InstalledApp> {
        let apps_by_id = self.apps_by_id();
        let rows = crate::stores::selectors::resolve_installed_platform_rows(
            &self.library.installed_apps,
            &apps_by_id,
            &self.library.installed_hydrated_by_id,
            host_platform(),
        );
        select_platform_filtered_installed(
            &self.library.installed_apps,
            &rows,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn filtered_updates(&self) -> Vec<UpdateItem> {
        let apps_by_id = self.apps_by_id();
        let rows = crate::stores::selectors::resolve_installed_platform_rows(
            &self.library.installed_apps,
            &apps_by_id,
            &self.library.installed_hydrated_by_id,
            host_platform(),
        );
        select_platform_filtered_updates(
            &self.library.updates,
            &rows,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn sidebar_updates_count(&self) -> usize {
        let apps_by_id = self.apps_by_id();
        sidebar_updates_count(
            &self.library.installed_apps,
            &self.library.updates,
            &self.library.update_rules,
            &apps_by_id,
            &self.library.installed_hydrated_by_id,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
            host_platform(),
        )
    }

    pub fn sidebar_favorites_count(&self) -> usize {
        sidebar_favorites_count(
            &self.library.favorite_ids,
            &self.catalog.full_merged_catalog_apps,
            &self.catalog.uncataloged_extra_apps,
            &self.platform_filter.selected_platforms,
            &self.platform_filter.resolved_other_ids,
        )
    }

    pub fn pending_group_counts(&self) -> PendingGroupCounts {
        let Some(entries) = self.library.custom_app_entries.as_deref() else {
            return PendingGroupCounts::default();
        };
        crate::stores::selectors::select_pending_group_counts(
            entries,
            &self.platform_filter.selected_platforms,
        )
    }

    pub fn sidebar_pending_count(&self) -> usize {
        let Some(entries) = self.library.custom_app_entries.as_deref() else {
            return 0;
        };
        sidebar_pending_count(entries, &self.platform_filter.selected_platforms)
    }

    pub fn sidebar_platform_counts(&self) -> PlatformCounts {
        let catalog_counts = select_platform_counts(
            &self.catalog.full_merged_catalog_apps,
            &self.platform_filter.resolved_other_ids,
        );
        let search_counts = (self.navigation.current_view == ViewType::Home
            && !self.catalog.search_query.trim().is_empty())
        .then(|| {
            let search_merged = self.catalog.search_merged_apps();
            let online = self.annotated_online_apps();
            let combined = if online.is_empty() {
                search_merged
            } else {
                merge_apps_for_platform_counts(&search_merged, &online)
            };
            select_platform_counts(&combined, &self.platform_filter.resolved_other_ids)
        });

        self.platform_filter.effective_sidebar_counts(
            self.navigation.current_view,
            catalog_counts,
            search_counts,
        )
    }
}

fn load_search_history(core: &yezi_core::runtime::CoreRuntime) -> Vec<String> {
    core.social().get_search_history().unwrap_or_else(|err| {
        log::warn!(target: "app", "Failed to load search history: {err}");
        Vec::new()
    })
}

/// 批量更新单项结果（主线程据此收尾 `DownloadStore` 任务）。
enum BatchItemOutcome {
    Succeeded,
    Unverified(String),
    Failed(String),
}

/// [`AppStore::lazy_backfill_platforms_then`] 回传的回填结果。
#[derive(Debug, Clone, Default)]
pub struct PlatformBackfillOutcome {
    /// canonical id → 回填得到的平台列表。
    pub patched: HashMap<String, Vec<String>>,
    /// 确认无平台信息、归入 `Other` 的 canonical id。
    pub confirmed_other: Vec<String>,
    /// 回填期间搜索世代已变化，结果未写回目录。
    pub stale: bool,
}
