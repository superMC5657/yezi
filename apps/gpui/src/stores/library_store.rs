//! 已装应用、更新与规则、收藏与关注、自维护草稿、OAuth 用户态、主机配额与设置快照状态域。

use crate::i18n::Locale;
use crate::stores::selectors::{is_local_library_status, row_alias_keys};
use crate::theme::{FontScale, ThemePreference, UiScale};
use std::collections::{BTreeSet, HashMap, HashSet};
use yezi_core::db::CustomAppEntry;
use yezi_core::events::UpdateCheckProgress;
use yezi_core::forge::canonical_lookup_id;
use yezi_core::models::{
    AppSummary, HostQuotaEvent, InstalledApp, SharedUpdateItem, UpdateItem, UpdateRule,
    WatchDismissedEntry, WatchUpdatedPayload, WatchedApp,
};
use yezi_core::oauth::OAuthUser;

/// 自动检查更新频率。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateFrequency {
    #[default]
    Startup,
    Daily,
    Manual,
}

impl UpdateFrequency {
    pub fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("daily") => Self::Daily,
            Some("manual") => Self::Manual,
            _ => Self::Startup,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Daily => "daily",
            Self::Manual => "manual",
        }
    }
}

/// 关注更新提醒频率。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WatchNotifyFrequency {
    Startup,
    #[default]
    Daily,
}

impl WatchNotifyFrequency {
    pub fn from_setting(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("startup") => Self::Startup,
            _ => Self::Daily,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Daily => "daily",
        }
    }
}

/// 强类型应用设置快照（对应 `yezi_core::services::settings::get_settings`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub theme: ThemePreference,
    pub language: Locale,
    pub ui_scale: UiScale,
    pub font_scale: FontScale,
    pub font_size_raw: String,
    pub portable_dir: String,
    pub shared_dir: String,
    pub download_dir: String,
    pub custom_scan_dirs: String,
    pub active_mirror: String,
    pub launch_on_startup: bool,
    pub update_frequency: UpdateFrequency,
    pub detail_cache_ttl_minutes: i64,
    pub asset_cache_max_mb: u64,
    pub asset_cache_max_files: usize,
    pub catalog_source_urls: Option<Vec<String>>,
    /// 后端用 JSON null 表示已保存的源列表损坏，不等同于未读取。
    pub catalog_sources_invalid: bool,
    pub watch_notify_frequency: WatchNotifyFrequency,
    pub show_custom: bool,
    pub enable_local_affinity: bool,
    pub enable_github_affinity: bool,
    pub strict_errors: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        let cfg = yezi_core::config::get_project_config();
        Self {
            theme: ThemePreference::System,
            language: Locale::ZhCn,
            ui_scale: UiScale::Scale100,
            font_scale: FontScale::Standard,
            font_size_raw: "14".to_string(),
            portable_dir: "%LOCALAPPDATA%\\Programs\\yezi-apps".to_string(),
            shared_dir: yezi_core::installer::paths::DEFAULT_SHARED_DIR.to_string(),
            download_dir: "~/Downloads".to_string(),
            custom_scan_dirs: "[]".to_string(),
            active_mirror: "direct".to_string(),
            launch_on_startup: false,
            update_frequency: UpdateFrequency::Startup,
            detail_cache_ttl_minutes: cfg.cache.detail_ttl_minutes,
            asset_cache_max_mb: cfg.cache.asset_max_mb,
            asset_cache_max_files: cfg.cache.asset_max_files,
            catalog_source_urls: None,
            catalog_sources_invalid: false,
            watch_notify_frequency: WatchNotifyFrequency::Daily,
            show_custom: true,
            enable_local_affinity: true,
            enable_github_affinity: true,
            strict_errors: cfg.runtime.strict_errors,
        }
    }
}

fn parse_bool(raw: Option<&String>, default: bool) -> bool {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("true" | "1") => true,
        Some("false" | "0") => false,
        _ => default,
    }
}

impl AppSettings {
    pub(super) fn apply_catalog_sources(&mut self, raw: Option<&str>) {
        self.catalog_source_urls = raw.and_then(|v| serde_json::from_str(v).ok());
        self.catalog_sources_invalid = raw.is_some_and(|v| v.trim() == "null");
    }

    /// 从 `get_settings()` 键值映射解析并按后端同口径回退默认值。
    pub fn from_persisted(map: &HashMap<String, String>) -> Self {
        let mut s = Self::default();
        if let Some(v) = map.get("theme") {
            s.theme = ThemePreference::from_setting(Some(v));
        }
        if let Some(v) = map.get("language") {
            s.language = Locale::from_setting(v);
        }
        if let Some(v) = map.get("ui_scale") {
            s.ui_scale = UiScale::from_setting(Some(v));
        }
        if let Some(v) = map.get("font_size") {
            s.font_scale = FontScale::from_setting(Some(v));
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                s.font_size_raw = trimmed.to_string();
            }
        }
        if let Some(v) = map.get("portable_dir") {
            if !v.trim().is_empty() {
                s.portable_dir = v.clone();
            }
        }
        if let Some(v) = map.get("shared_dir") {
            if !v.trim().is_empty() {
                s.shared_dir = v.clone();
            }
        }
        if let Some(v) = map.get("download_dir") {
            if !v.trim().is_empty() {
                s.download_dir = v.clone();
            }
        }
        if let Some(v) = map.get("custom_scan_dirs") {
            s.custom_scan_dirs = v.clone();
        }
        if let Some(v) = map.get("active_mirror") {
            s.active_mirror = v.clone();
        }
        s.launch_on_startup = parse_bool(map.get("launch_on_startup"), s.launch_on_startup);
        s.update_frequency =
            UpdateFrequency::from_setting(map.get("update_frequency").map(String::as_str));
        if let Some(v) = map.get("detail_cache_ttl_minutes") {
            if let Ok(n) = v.trim().parse::<i64>() {
                s.detail_cache_ttl_minutes = n;
            }
        }
        if let Some(v) = map.get("asset_cache_max_mb") {
            if let Ok(n) = v.trim().parse::<u64>() {
                if n > 0 {
                    s.asset_cache_max_mb = n;
                }
            }
        }
        if let Some(v) = map.get("asset_cache_max_files") {
            if let Ok(n) = v.trim().parse::<usize>() {
                if n > 0 {
                    s.asset_cache_max_files = n;
                }
            }
        }
        s.apply_catalog_sources(map.get("catalog_source_urls").map(String::as_str));
        s.watch_notify_frequency = WatchNotifyFrequency::from_setting(
            map.get("watch_notify_frequency").map(String::as_str),
        );
        s.show_custom = parse_bool(map.get("show_custom"), s.show_custom);
        s.enable_local_affinity =
            parse_bool(map.get("enable_local_affinity"), s.enable_local_affinity);
        s.enable_github_affinity =
            parse_bool(map.get("enable_github_affinity"), s.enable_github_affinity);
        s.strict_errors = parse_bool(map.get("strict_errors"), s.strict_errors);
        s
    }
}

#[derive(Debug, Clone)]
pub enum ReviewPlan {
    Removal(yezi_core::services::UninstallOutcome),
    Action {
        token: String,
        target: String,
        detail: String,
        action: yezi_core::services::LifecycleAction,
        continue_after_consent: bool,
    },
}

#[derive(Debug, Clone)]
pub struct UninstallReview {
    pub id: String,
    pub name: String,
    pub plan: ReviewPlan,
    pub selected: std::collections::BTreeSet<usize>,
    pub busy: bool,
    pub report: Option<yezi_core::services::CleanupReport>,
    pub error: Option<String>,
    /// Installed location, offered as "open folder" when YeZi cannot remove the app.
    pub target: Option<String>,
    /// The preview itself refused: nothing was attempted.
    pub blocked: bool,
}

impl UninstallReview {
    pub fn new(id: String, name: String, plan: ReviewPlan) -> Self {
        Self {
            id,
            name,
            plan,
            selected: Default::default(),
            busy: false,
            report: None,
            error: None,
            target: None,
            blocked: false,
        }
    }

    pub fn token(&self) -> &str {
        use yezi_core::services::UninstallOutcome::*;
        match &self.plan {
            ReviewPlan::Removal(Confirm { token, .. } | Done { token, .. })
            | ReviewPlan::Action { token, .. } => token,
            ReviewPlan::Removal(NeedsReview { .. } | Cancelled) => "",
        }
    }

    pub fn finished(&self) -> bool {
        self.report.is_some()
            || (matches!(self.plan, ReviewPlan::Action { .. }) && self.error.is_some())
    }

    pub fn presentation_key(&self) -> &str {
        if self.token().is_empty() {
            &self.id
        } else {
            self.token()
        }
    }

    pub fn removal_notice(&self) -> Option<&str> {
        use yezi_core::services::UninstallOutcome::*;
        match &self.plan {
            ReviewPlan::Removal(Done { warning, .. }) => warning.as_deref(),
            ReviewPlan::Removal(NeedsReview { message }) => Some(message),
            _ => None,
        }
    }
}

/// 跨视图共享库状态域。
#[derive(Debug, Clone, Default)]
pub struct LibraryStore {
    pub installed_apps: Vec<InstalledApp>,
    pub(super) installed_revision: u64,
    inventory_seq: u64,
    pub(super) check_after_inventory: bool,
    /// 最新一轮盘点负责发出卸载反馈。带警告或待核对的回执已有单独的复核提示。
    pub(super) uninstall_feedback: Vec<Option<String>>,
    /// 原始 ID 与规范键共用首个匹配行，与按序查找一致。
    installed_by_id: HashMap<String, usize>,
    pub installed_loaded: bool,
    pub install_load_error: Option<String>,
    pub installing_app_ids: HashSet<String>,
    pub uninstall_reviews: std::collections::VecDeque<UninstallReview>,
    pub uninstalling_app_ids: HashSet<String>,
    pub review_epoch: u64,
    pub history_revision: u64,
    pub pending_actions: HashSet<String>,
    /// 正在变更状态的收录条目。
    pub changing_custom_ids: HashSet<String>,
    /// 不在全量目录内的已装应用水合缓存（含被隐藏目录项回退），key 为 `canonical_lookup_id`。
    pub installed_hydrated_by_id: HashMap<String, AppSummary>,

    pub updates: Vec<SharedUpdateItem>,
    pub update_rules: Vec<UpdateRule>,
    pub is_checking_updates: bool,
    pub is_updating_all: bool,
    pub update_check_progress: Option<UpdateCheckProgress>,

    pub favorite_ids: BTreeSet<String>,
    pub watched_ids: BTreeSet<String>,
    pub watch_notifications: Vec<WatchUpdatedPayload>,
    pub dismissed_watches: Vec<WatchDismissedEntry>,

    /// `None` 表示尚未加载；`Some(vec)` 为后端 `custom_apps` 全量行（含已归档）。
    pub custom_app_entries: Option<Vec<CustomAppEntry>>,
    /// 卡片防重复移入包含已归档别名，详情与广场分别只认未归档行和本地库成员。
    custom_aliases: HashSet<String>,
    unarchived_ids: HashSet<String>,
    local_library_ids: HashSet<String>,
    /// 乐观移入抑制集（`AppEvent::CustomAppsChanged { app_id }` 时写入，重拉完成后清空）。
    moved_in_ids: HashSet<String>,

    pub oauth_user: Option<OAuthUser>,
    pub host_quotas: HashMap<String, HostQuotaEvent>,
    pub settings: AppSettings,
    pub catalog_syncing: bool,
}

impl LibraryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_login(&self) -> Option<&str> {
        self.oauth_user
            .as_ref()
            .filter(|user| !user.is_expired)
            .map(|user| user.login.trim())
            .filter(|login| !login.is_empty())
    }

    pub(super) fn begin_inventory(&mut self) -> (u64, u64) {
        self.inventory_seq = self.inventory_seq.wrapping_add(1);
        (self.inventory_seq, self.installed_revision)
    }

    pub(super) fn inventory_superseded(&self, (seq, _): (u64, u64)) -> bool {
        self.inventory_seq != seq
    }

    pub(super) fn inventory_current(&self, ticket: (u64, u64)) -> bool {
        !self.inventory_superseded(ticket) && self.installed_revision == ticket.1
    }

    fn matches_installed(&self, item: &UpdateItem) -> bool {
        !self.installed_loaded
            || self
                .installed_by_key(&canonical_lookup_id(&item.app_id))
                .is_some_and(|app| app.version.trim() == item.current_version.trim())
    }

    /// 事件泵、规则对话框及旧请求均可能晚于本地列表。
    pub(crate) fn replace_updates(&mut self, mut updates: Vec<SharedUpdateItem>) {
        updates.retain(|item| self.matches_installed(item));
        self.updates = updates;
    }

    pub fn set_installed_apps(&mut self, apps: Vec<InstalledApp>) {
        self.installed_apps = apps;
        self.installed_loaded = true;
        self.reindex_installed();
        self.install_load_error = None;
    }

    /// 先合入已提交的单项回执，批量完成后再统一执行全库刷新。
    pub(crate) fn upsert_installed(&mut self, app: InstalledApp) {
        let key = canonical_lookup_id(&app.app_id);
        if let Some(&index) = self.installed_by_id.get(&key) {
            self.installed_apps[index] = app;
        } else {
            self.installed_apps.push(app);
        }
        self.reindex_installed();
    }

    /// 取消纳管或卸载后重读失败时，剩余行的位置也会变化。
    pub(crate) fn remove_installed_key(&mut self, key: &str) {
        self.installed_apps
            .retain(|app| canonical_lookup_id(&app.app_id) != key);
        self.reindex_installed();
    }

    fn reindex_installed(&mut self) {
        self.installed_revision = self.installed_revision.wrapping_add(1);
        crate::frame_trace::count("build.installed");
        self.installed_by_id.clear();
        for (idx, app) in self.installed_apps.iter().enumerate() {
            let key = canonical_lookup_id(&app.app_id);
            self.installed_by_id
                .entry(app.app_id.clone())
                .or_insert(idx);
            if !key.is_empty() && key != app.app_id {
                self.installed_by_id.entry(key).or_insert(idx);
            }
        }
        let previous = std::mem::take(&mut self.updates);
        self.replace_updates(previous);
    }

    pub(crate) fn installed_by_key(&self, key: &str) -> Option<&InstalledApp> {
        self.installed_apps.get(*self.installed_by_id.get(key)?)
    }

    pub fn is_installed(&self, app_id: &str) -> bool {
        let key = canonical_lookup_id(app_id);
        !key.is_empty() && self.installed_by_id.contains_key(&key)
    }

    /// 已安装，且由它自己更新（见 [`InstalledApp::is_self_managed`]）。
    pub fn is_self_managed(&self, app_id: &str) -> bool {
        self.installed_by_key(&canonical_lookup_id(app_id))
            .is_some_and(InstalledApp::is_self_managed)
    }

    pub fn is_custom_or_moved_in(&self, app_id: &str) -> bool {
        let key = canonical_lookup_id(app_id);
        !key.is_empty() && (self.moved_in_ids.contains(&key) || self.unarchived_ids.contains(&key))
    }

    pub fn set_favorites_from_raw(&mut self, raw_ids: &[String]) {
        self.favorite_ids = raw_ids
            .iter()
            .map(|id| canonical_lookup_id(id))
            .filter(|id| !id.is_empty())
            .collect();
    }

    pub fn set_watched_from_entries(&mut self, entries: &[WatchedApp]) {
        self.watched_ids = entries
            .iter()
            .map(|e| canonical_lookup_id(&e.app_id))
            .filter(|id| !id.is_empty())
            .collect();
    }

    /// 事件可能晚于取消关注或同版本的已读操作到达。
    pub fn accepts_watch_update(&self, payload: &WatchUpdatedPayload) -> bool {
        let key = canonical_lookup_id(&payload.app_id);
        self.watched_ids.contains(&key)
            && !self.dismissed_watches.iter().any(|item| {
                item.version == payload.version && canonical_lookup_id(&item.app_id) == key
            })
    }

    /// 合入实时 `WatchUpdated` 推送：去重后置顶最新条目。
    pub fn push_watch_notification(&mut self, payload: WatchUpdatedPayload) {
        let key = canonical_lookup_id(&payload.app_id);
        self.dismissed_watches
            .retain(|item| canonical_lookup_id(&item.app_id) != key);
        self.watch_notifications
            .retain(|item| canonical_lookup_id(&item.app_id) != key);
        self.watch_notifications.insert(0, payload);
    }

    /// 启动/刷新读取持久化关注提醒时保留到达在途的实时提醒。
    pub fn merge_watch_notifications(&mut self, pending: Vec<WatchUpdatedPayload>) {
        let live_keys: HashSet<String> = self
            .watch_notifications
            .iter()
            .map(|n| canonical_lookup_id(&n.app_id))
            .collect();
        for item in pending {
            let key = canonical_lookup_id(&item.app_id);
            if !live_keys.contains(&key) {
                self.watch_notifications.push(item);
            }
        }
    }

    /// 同一应用的待处理提醒与已读记录互斥：待处理存在时过滤掉对应已读记录。
    pub fn active_dismissed_watches(&self) -> Vec<WatchDismissedEntry> {
        if self.watch_notifications.is_empty() {
            return self.dismissed_watches.clone();
        }
        let pending_keys: HashSet<String> = self
            .watch_notifications
            .iter()
            .map(|n| canonical_lookup_id(&n.app_id))
            .collect();
        self.dismissed_watches
            .iter()
            .filter(|d| !pending_keys.contains(&canonical_lookup_id(&d.app_id)))
            .cloned()
            .collect()
    }

    /// 流式更新检查发现单项可更新应用：原地更新或追加，不破坏现有列表。
    pub fn upsert_update_item(&mut self, item: SharedUpdateItem) {
        if !self.matches_installed(&item) {
            return;
        }
        let key = canonical_lookup_id(&item.app_id);
        if let Some(slot) = self
            .updates
            .iter_mut()
            .find(|u| canonical_lookup_id(&u.app_id) == key)
        {
            *slot = item;
        } else {
            self.updates.push(item);
        }
    }

    pub fn remove_updates_for(&mut self, app_id: &str) {
        let key = canonical_lookup_id(app_id);
        self.updates
            .retain(|u| canonical_lookup_id(&u.app_id) != key);
    }

    pub fn set_custom_app_entries(&mut self, entries: Vec<CustomAppEntry>) {
        crate::frame_trace::count("build.collected");
        self.custom_aliases.clear();
        self.unarchived_ids.clear();
        self.local_library_ids.clear();
        for entry in &entries {
            self.custom_aliases.extend(row_alias_keys(
                &entry.id,
                Some(&entry.item.owner),
                Some(&entry.item.repo),
                None,
            ));
            if !entry.archived {
                self.unarchived_ids.insert(canonical_lookup_id(&entry.id));
                if is_local_library_status(Some(&entry.status)) {
                    self.local_library_ids
                        .insert(entry.item.id.trim().to_ascii_lowercase());
                }
            }
        }
        self.custom_app_entries = Some(entries);
        self.moved_in_ids.clear();
    }

    pub fn note_optimistic_move_in(&mut self, raw_id: &str) {
        self.moved_in_ids
            .extend(row_alias_keys(raw_id, None, None, None));
    }

    pub(crate) fn rollback_move_in(&mut self, key: &str) {
        self.moved_in_ids.remove(key);
    }

    pub fn is_moving_in(&self, key: &str) -> bool {
        self.moved_in_ids.contains(key)
    }

    pub fn has_custom_id(&self, key: &str) -> bool {
        self.custom_aliases.contains(key) || self.moved_in_ids.contains(key)
    }

    pub fn is_local_library_key(&self, key: &str) -> bool {
        self.local_library_ids.contains(key)
    }

    pub fn upsert_host_quota(&mut self, ev: HostQuotaEvent) {
        let host = ev.resource.key(&ev.host);
        if ev.rate_limit_remaining.is_none()
            && ev.rate_limit_limit.is_none()
            && ev.rate_limit_reset.is_none()
        {
            self.host_quotas.remove(&host);
        } else {
            self.host_quotas.insert(host, ev);
        }
    }

    pub fn replace_host_quotas(&mut self, quotas: Vec<HostQuotaEvent>) {
        self.host_quotas.clear();
        for q in quotas {
            self.upsert_host_quota(q);
        }
    }

    pub fn apply_persisted_settings(&mut self, map: &HashMap<String, String>) {
        self.settings = AppSettings::from_persisted(map);
    }
}

#[cfg(test)]
mod catalog_sources_tests {
    use super::*;

    #[test]
    fn only_an_explicit_null_marks_sources_as_corrupt() {
        for raw in [None, Some(""), Some("{broken"), Some("[false]")] {
            let mut settings = AppSettings::default();
            settings.apply_catalog_sources(raw);
            assert!(settings.catalog_source_urls.is_none());
            assert!(!settings.catalog_sources_invalid);
        }
        let mut settings = AppSettings::default();
        settings.apply_catalog_sources(Some("null"));
        assert!(settings.catalog_source_urls.is_none());
        assert!(settings.catalog_sources_invalid);
        settings.apply_catalog_sources(Some("[]"));
        assert_eq!(settings.catalog_source_urls, Some(vec![]));
        assert!(!settings.catalog_sources_invalid);
        settings.apply_catalog_sources(None);
        assert!(settings.catalog_source_urls.is_none());
        assert!(!settings.catalog_sources_invalid);
    }
}
