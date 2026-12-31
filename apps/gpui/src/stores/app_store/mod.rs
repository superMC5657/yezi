//! 全局响应式根状态协调器（`AppStore`）：
//! 统一装载启动快照、消费 10 类 `CoreEvent` 与 `Lagged` 快照重建、
//! 分发 10 类强类型 `AppEvent`，并暴露跨视图同源派生选择器。

#[cfg(test)]
mod async_io_tests;
mod catalog;
mod events;
mod install;
mod library;
mod navigation;
mod platform;
mod queries;
mod repository_star;
mod settings;
mod startup;

#[cfg(test)]
pub(crate) use install::install_mode_for_update_flag;
pub use library::{EntryChange, EntryWrite};
pub use platform::PlatformBackfillOutcome;
pub use queries::AppCardState;

use crate::app_runtime::{
    on_core_event_with_coverage, on_resync_snapshot, spawn_core, CoreEventSubscription, TaskSlot,
    YeziGlobal,
};
use crate::components::ToastStore;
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
    PlatformId, LEGACY_UI_PREF_PLATFORM_FILTER_KEY, LITE_TARGET_CAP, UI_PREF_PLATFORM_FILTER_KEY,
};
use crate::stores::repo_enrich_cache::RepoEnrichCache;
use crate::stores::search_store::SearchStore;
use crate::stores::selectors::{
    host_platform, merge_apps_for_platform_counts, select_favorites_view_apps,
    select_platform_counts, select_platform_filtered_apps, sidebar_favorites_count,
    sidebar_pending_count,
};
use crate::stores::starred_store::StarredSessionStore;
use crate::theme::{apply_theme_settings, NoticeTone, YeziTheme};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use yezi_core::db::{CustomAppEntry, UI_PREF_RECENT_VIEWS_MASK};
use yezi_core::events::CoreEvent;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::github::models::CatalogItem;
use yezi_core::models::{
    AppSummary, InstalledApp, SharedUpdateItem, UpdateItem, WatchUpdatedPayload,
};
use yezi_core::oauth::OAuthUser;
use yezi_core::runtime::{CoreRuntime, RuntimeSnapshot};

#[derive(Clone)]
struct GlobalAppStore(Entity<AppStore>);

impl Global for GlobalAppStore {}

/// 下载任务元数据解析（分离借用以兼容 `self.downloads` 可变更新）。
fn resolve_download_meta_from(
    catalog: &CatalogStore,
    library: &LibraryStore,
    key: &str,
    raw_id: &str,
) -> DownloadTaskMeta {
    crate::frame_trace::count("derive.download_meta");
    let lookup_key = canonical_lookup_id(key);
    let summary = catalog
        .merged_by_key(&lookup_key)
        .or_else(|| catalog.find_by_id(raw_id));
    if let Some(s) = summary {
        return DownloadTaskMeta {
            app_name: s.core.name.clone(),
            icon: (!s.core.icon.trim().is_empty()).then(|| s.core.icon.clone()),
            icon_bg: (!s.core.icon_bg.trim().is_empty()).then(|| s.core.icon_bg.clone()),
        };
    }
    if let Some(inst) = library.installed_by_key(&lookup_key) {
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
    local_search_read: TaskSlot,
    pub(crate) online_search_read: TaskSlot,
    search_readers: HashSet<gpui::EntityId>,
    pub enrich_cache: RepoEnrichCache,
    pub starred_session: StarredSessionStore,
    repository_stars: repository_star::Stars,
    toast_store: Option<Entity<ToastStore>>,
    icon_store: Option<Entity<IconStore>>,
    core_subs: Vec<CoreEventSubscription>,
    icon_subscription: Option<gpui::Subscription>,
    pending_changes: Option<events::CoreChanges>,
    views: super::view_dependencies::ViewDependencies,
    startup_loaded: bool,
    startup_request: u64,
    startup_lanes: u8,
    download_events_revision: u64,
    download_events_by_id: HashMap<String, u64>,
    startup_quota_updates: HashSet<String>,
    persisted_settings: HashMap<String, String>,
    pending_settings: HashMap<String, (u64, String)>,
    settings_serial: u64,
    last_setting_edits: HashMap<String, u64>,
    settings_reload_serial: u64,
    social_write_serials: HashMap<String, u64>,
    delivered_startup_catalog_token: Option<u64>,
    oauth_load_seq: u64,
    catalog_load_seq: u64,
    recent_views_dirty: bool,
    recent_views_revision: u64,
    custom_reload_seq: u64,
    installed_hydrate_seq: u64,
    search_projection: std::cell::RefCell<Option<std::rc::Rc<queries::SearchProjection>>>,
    allowed_catalog: std::cell::RefCell<Option<queries::AllowedCatalog>>,
    pub(crate) plugins: Option<Arc<yezi_core::services::plugins::Snapshot>>,
    last_resync_generation: u64,
    pub(crate) updates_revision: u64,
    update_source_revision: u64,
    update_stream_invalidated: bool,
    update_rules_revision: u64,
    inventory_mutations_pending: usize,
    inventory_refresh_deferred: bool,
    pub(crate) downloads_revision: u64,
    installed_platforms: std::cell::RefCell<Option<queries::InstalledPlatforms>>,
    installs: install::InstallQueue,
    /// 平台回填写回目录后递增，供持有本地列表副本的视图判断是否需重读。
    pub platform_backfill_generation: u64,
    watch_check: library::WatchCheck,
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
            local_search_read: TaskSlot::default(),
            online_search_read: TaskSlot::default(),
            search_readers: HashSet::new(),
            enrich_cache: RepoEnrichCache::new(),
            starred_session: StarredSessionStore::new(),
            repository_stars: Default::default(),
            toast_store,
            icon_store,
            core_subs: Vec::new(),
            icon_subscription: None,
            pending_changes: None,
            views: Default::default(),
            startup_loaded: false,
            startup_request: 0,
            startup_lanes: 0,
            download_events_revision: 0,
            download_events_by_id: HashMap::new(),
            startup_quota_updates: HashSet::new(),
            persisted_settings: HashMap::new(),
            pending_settings: HashMap::new(),
            settings_serial: 0,
            last_setting_edits: HashMap::new(),
            settings_reload_serial: 0,
            social_write_serials: HashMap::new(),
            delivered_startup_catalog_token: None,
            oauth_load_seq: 0,
            catalog_load_seq: 0,
            recent_views_dirty: false,
            recent_views_revision: 0,
            custom_reload_seq: 0,
            installed_hydrate_seq: 0,
            search_projection: Default::default(),
            allowed_catalog: Default::default(),
            updates_revision: 0,
            update_source_revision: 0,
            update_stream_invalidated: false,
            update_rules_revision: 0,
            inventory_mutations_pending: 0,
            inventory_refresh_deferred: false,
            plugins: None,
            last_resync_generation: 0,
            downloads_revision: 0,
            installed_platforms: Default::default(),
            installs: Default::default(),
            platform_backfill_generation: 0,
            watch_check: library::WatchCheck::default(),
        };

        if let Some(global) = YeziGlobal::try_global(cx) {
            store.load_initial_preferences(global, cx);
        }
        store
    }

    /// 初始化全局 `AppStore`、挂载 `CoreEvent` 与 `resync_snapshot` 监听器并开始装载启动快照。
    pub fn init(cx: &mut App) -> Entity<Self> {
        let entity = cx.new(|cx| Self::new(cx));
        Self::install_global(cx, entity.clone());

        let weak_ev = entity.downgrade();
        let ev_sub = on_core_event_with_coverage(cx, move |event, covered, cx| {
            let _ = weak_ev.update(cx, |store, cx| {
                store.handle_pumped_event(event, covered, cx);
            });
        });

        let weak_resync = entity.downgrade();
        let resync_sub = on_resync_snapshot(cx, move |snapshot, cx| {
            let _ = weak_resync.update(cx, |store, cx| {
                store.handle_resync_snapshot(snapshot, cx);
            });
        });

        entity.update(cx, |store, cx| {
            store.bind_icon_writes(cx);
            store.core_subs.push(ev_sub);
            store.core_subs.push(resync_sub);
            if YeziGlobal::try_global(cx).is_some() {
                store.refresh_plugins(0, cx);
                store.load_startup_snapshot(cx);
            }
        });

        entity
    }

    fn refresh_plugins(&self, revision: u64, cx: &mut Context<Self>) {
        if self
            .plugins
            .as_ref()
            .is_some_and(|p| p.revision >= revision)
        {
            return;
        }
        if let Some(global) = YeziGlobal::try_global(cx) {
            let plugins = global.core.plugins.clone();
            spawn_core(cx, async move { plugins.snapshot() }, Self::show_plugins).detach();
        }
    }

    /// Takes over a plugin snapshot unless a newer one is already shown.
    pub(crate) fn show_plugins(
        &mut self,
        next: yezi_core::services::plugins::Snapshot,
        cx: &mut Context<Self>,
    ) {
        if self
            .plugins
            .as_ref()
            .is_none_or(|p| next.revision > p.revision)
        {
            self.plugins = Some(Arc::new(next));
            cx.notify();
        }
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
}
