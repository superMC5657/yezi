pub use yezi_catalog::{github, icons, launchpad, oauth, recommend, repositories, trends};
pub use yezi_db as db;
pub use yezi_db::error;
#[cfg(yezi_desktop)]
pub use yezi_desktop::{deeplink, installer, self_update, window_material, window_size};
pub use yezi_model::date_utils;
pub use yezi_net::{app_dirs, events, forge, log_support, mirror, proxy};
pub mod config {
    pub use yezi_db::catalog::embedded_catalog_json;
    pub use yezi_net::config::*;
}
pub mod models;
pub use yezi_assets as release_assets;
pub mod event_stream;
pub mod runtime;
#[cfg(yezi_desktop)]
pub use yezi_scanner as scanner;
#[cfg(all(test, yezi_desktop))]
mod installer_e2e_tests;
pub mod services;
#[cfg(test)]
pub(crate) use yezi_net::test_support;
#[cfg(yezi_desktop)]
pub mod userdata;
pub mod z_log;

pub use error::{AppError, AppErrorKind, AppResult};
pub use yezi_model::homepage::validate_external_http_url;
pub use yezi_model::ReleaseChannel;
pub use yezi_model::{FetchErrorKind, FetchFailure};

use db::Database;
use events::EventHub;
use github::CatalogService;
use mirror::MirrorManager;
use runtime::RuntimeSignals;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct AppState {
    #[cfg(yezi_desktop)]
    pub(crate) plugin_session: std::sync::OnceLock<std::sync::Weak<yezi_plugins::Plugins>>,
    #[cfg(feature = "test-isolated-config")]
    draft_api: std::sync::OnceLock<String>,
    #[cfg(all(test, target_os = "linux"))]
    deb_test_system: std::sync::OnceLock<Arc<crate::installer::DebSandbox>>,
    pub db: Arc<Mutex<Database>>,
    pub catalog: CatalogService,
    pub mirror: Mutex<MirrorManager>,
    pub(crate) social_clock: Mutex<crate::launchpad::social::SocialClock>,
    pub(crate) device_login: Mutex<services::oauth::DeviceLogin>,
    apk_tasks: Mutex<Option<services::apk_download::Registry>>,
    file_exports: Mutex<Option<services::file_export::Registry>>,
    pub github_token: Mutex<Option<String>>,
    /// 清单同步串行互斥锁：防止启动后台增量同步与设置页手动同步并发交叉写库。
    pub sync_lock: tokio::sync::Mutex<()>,
    /// 登录成功后唤醒本地库刷新；尚无等待者时保留一次。
    pub(crate) login_notice: tokio::sync::Notify,
    /// 盘点串行化，不在文件探测或网络检查期间持有数据库锁。
    #[cfg(yezi_desktop)]
    pub(crate) inventory_scan: tokio::sync::Mutex<()>,
    #[cfg(yezi_desktop)]
    pub(crate) shared_scan_roots: services::scanner::SharedScanRoots,
    /// Unacknowledged startup catalog synchronization for this runtime.
    pub(crate) startup_catalog_synced: services::startup::StartupCatalogSync,
    /// 在途下载任务注册表（供 `cancel_download` 协同取消并保护安装期不误取消）。
    #[cfg(yezi_desktop)]
    pub downloads: crate::installer::DownloadRegistry,
    /// 按 canonical `app_id` 的安装/更新/卸载并发互斥锁。
    #[cfg(yezi_desktop)]
    pub install_locks: crate::installer::InstallLockRegistry,
    /// 实例级应用数据根目录（由 `CoreRuntime::bootstrap` 解析）。
    pub data_dir: PathBuf,
    /// 实例级缓存根目录（缺省 `<data_dir>/cache`，可经 `BootstrapOptions.cache_dir` 覆写）。
    pub cache_dir: PathBuf,
    /// 实例级生效发布通道（[`ReleaseChannel::Stable`] / [`ReleaseChannel::Preview`]）。
    pub channel: ReleaseChannel,
    /// 实例级强类型领域事件总线。
    pub events: Arc<EventHub>,
    /// 实例级信号路由（配额落库、401 吊销与事件广播）。
    pub(crate) signals: RuntimeSignals,
}

#[cfg(test)]
impl AppState {
    pub(crate) fn test_with(db: Database, catalog: CatalogService) -> Self {
        let data_dir = std::env::temp_dir().join(format!("yezi-test-{}", std::process::id()));
        Self::test_with_dir(db, catalog, data_dir)
    }

    pub(crate) fn test_with_dir(db: Database, catalog: CatalogService, data_dir: PathBuf) -> Self {
        let events = Arc::new(EventHub::default());
        let signals = RuntimeSignals::with_hub(Arc::clone(&events));
        let channel = crate::config::active_process_app_config().channel;
        Self {
            #[cfg(feature = "test-isolated-config")]
            draft_api: Default::default(),
            #[cfg(yezi_desktop)]
            plugin_session: Default::default(),
            db: Arc::new(Mutex::new(db)),
            catalog,
            mirror: Mutex::new(MirrorManager::new()),
            social_clock: Mutex::default(),
            device_login: Mutex::default(),
            apk_tasks: Mutex::default(),
            file_exports: Mutex::default(),
            github_token: Mutex::new(None),
            sync_lock: tokio::sync::Mutex::new(()),
            login_notice: Default::default(),
            startup_catalog_synced: Default::default(),
            #[cfg(yezi_desktop)]
            downloads: crate::installer::DownloadRegistry::new(),
            #[cfg(yezi_desktop)]
            install_locks: crate::installer::InstallLockRegistry::new(),
            #[cfg(yezi_desktop)]
            inventory_scan: tokio::sync::Mutex::new(()),
            #[cfg(yezi_desktop)]
            shared_scan_roots: Default::default(),
            cache_dir: data_dir.join("cache"),
            data_dir,
            channel,
            events,
            signals,
            #[cfg(target_os = "linux")]
            deb_test_system: Default::default(),
        }
    }
}

pub use yezi_model::{
    evict_oldest_by_order, now_ms, now_secs, sha256_digest_hex, verify_sha256_str,
};

impl AppState {
    /// 集中收敛 `state.db.lock()` 样板（含毒锁映射）。
    pub fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        self.db.lock().map_err(|e| e.to_string())
    }

    /// 图标缓存目录（`<data_dir>/icons`）。
    pub fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }

    /// 通用缓存目录（默认 `<data_dir>/cache`，优先返回 `BootstrapOptions.cache_dir` 注入目录）。
    pub fn cache_dir(&self) -> PathBuf {
        self.cache_dir.clone()
    }

    /// 在本实例 [`RuntimeSignals`] 任务局部作用域内执行异步逻辑，确保深层 HTTP 辅助函数把 401/配额路由到此实例。
    pub async fn scope<F: std::future::Future>(&self, fut: F) -> F::Output {
        // Box the service future before adding two task-local frames. Some
        // detail/readme flows carry sizeable network futures in debug builds.
        self.signals
            .scope(self.catalog.context.scope(Box::pin(fut)))
            .await
    }

    /// 发射亲和度画像变更事件。
    pub fn notify_affinity_updated(&self) {
        self.signals.notify_affinity_updated();
    }

    /// 触发 401 吊销 + `OAuthExpired` 通知。
    pub fn notify_auth_expired(&self) {
        self.signals.notify_auth_expired();
    }

    /// 上报响应头中的速率限制配额到本实例工作协程。
    pub fn notify_rate_limit(&self, host: &str, headers: &reqwest::header::HeaderMap) {
        notify_rate_limit_with(Some(&self.signals), host, headers);
    }

    /// 为仓库与讨论请求捕获当前账号及缓存写入代际。
    pub(crate) fn social_request(
        &self,
        pulse: bool,
    ) -> crate::launchpad::social::SocialRequest<'_> {
        crate::launchpad::social::SocialRequest::begin(
            &self.github_token,
            &self.social_clock,
            self.active_github_token(),
            pulse,
        )
    }

    /// 获取当前生效的 GitHub API 访问令牌（OAuth 登录令牌优先，其次主机令牌）。
    pub(crate) fn active_github_token(&self) -> Option<String> {
        // 内存命中不取库锁：调用方可能已持有 `db` 锁。
        if let Some(tok) = self
            .github_token
            .lock()
            .ok()
            .and_then(|t| t.as_deref().map(str::trim).map(str::to_string))
            .filter(|t| !t.is_empty())
        {
            return Some(tok);
        }
        let db = self.db().ok()?;
        crate::oauth::resolve_github_token(&db, &self.github_token)
    }
}

impl AppState {
    #[cfg(yezi_desktop)]
    pub(crate) async fn durable<T, E>(
        &self,
        work: impl std::future::Future<Output = Result<T, E>> + Send + 'static,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<AppError> + Send + 'static,
    {
        let handle = tokio::runtime::Handle::current();
        #[cfg(test)]
        let work = crate::installer_e2e_tests::retain_installer_fixture_scope(work);
        self.signals
            .spawn_durable(&handle, work)
            .ok_or_else(|| AppError::new("runtime is shutting down"))?
            .await
            .map_err(|err| AppError::new(err.to_string()))?
    }
}

impl yezi_catalog::CatalogHost for AppState {
    #[cfg(yezi_desktop)]
    fn asset_target_host(&self) -> yezi_assets::TargetHost {
        #[cfg(test)]
        if let Ok(host) = crate::installer_e2e_tests::CHECKSUM_HOST_FIXTURE.try_with(|h| *h) {
            return host;
        }

        crate::installer::local_target_host()
    }

    fn db_handle(&self) -> &Arc<Mutex<Database>> {
        &self.db
    }

    fn catalog(&self) -> &CatalogService {
        &self.catalog
    }

    fn mirror(&self) -> &Mutex<MirrorManager> {
        &self.mirror
    }

    fn github_token_slot(&self) -> &Mutex<Option<String>> {
        &self.github_token
    }

    fn icons_dir(&self) -> PathBuf {
        AppState::icons_dir(self)
    }

    fn signals(&self) -> &RuntimeSignals {
        &self.signals
    }
}

#[cfg(yezi_desktop)]
impl yezi_desktop::installer::InstallerHost for AppState {
    #[cfg(all(test, target_os = "linux"))]
    fn deb_test_system(&self) -> Option<Arc<crate::installer::DebSandbox>> {
        self.deb_test_system.get().cloned()
    }
    #[cfg(all(windows, not(any(test, feature = "test-isolated-config"))))]
    fn windows_discovery(&self) -> bool {
        true
    }
    #[cfg(all(windows, not(any(test, feature = "test-isolated-config"))))]
    fn desktop_dir(&self) -> Option<PathBuf> {
        Some(crate::installer::paths::user_desktop_dir())
    }
    #[cfg(not(any(test, feature = "test-isolated-config")))]
    fn package_probe(&self) -> fn(&str) -> Option<Option<crate::installer::AssetKind>> {
        crate::installer::paths::probe_system_package_ownership
    }
    #[cfg(not(any(test, feature = "test-isolated-config")))]
    fn uninstaller_source(&self) -> yezi_desktop::installer::UninstallerSource {
        yezi_desktop::installer::resolve_uninstaller_command
    }
    fn history_db(&self) -> Option<Arc<Mutex<Database>>> {
        Some(self.db.clone())
    }
    fn installer_data_dir(&self) -> Option<PathBuf> {
        Some(self.data_dir.clone())
    }
    fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        AppState::db(self)
    }

    fn mirror(&self) -> &Mutex<MirrorManager> {
        &self.mirror
    }

    fn downloads(&self) -> &crate::installer::DownloadRegistry {
        &self.downloads
    }

    fn install_locks(&self) -> &crate::installer::InstallLockRegistry {
        &self.install_locks
    }

    fn get_catalog_item(&self, app_id: &str) -> Option<yezi_model::CatalogItem> {
        self.catalog.get_trusted_catalog_item(app_id)
    }

    fn resolve_detail<'a>(
        &'a self,
        app_id: &'a str,
        revalidate: bool,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = crate::AppResult<yezi_model::models::AppDetail>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let sources = crate::repositories::DetailSources::default();
            #[cfg(all(test, target_os = "linux"))]
            let api = installer_e2e_tests::DEB_API.try_with(Clone::clone).ok();
            #[cfg(all(test, target_os = "linux"))]
            let sources = crate::repositories::DetailSources {
                github_api_base: api.as_deref(),
                ..sources
            };
            if revalidate {
                crate::repositories::detail_service::resolve_app_detail_revalidated(
                    self, sources, app_id,
                )
                .await
            } else {
                crate::repositories::detail_service::resolve_app_detail(
                    self, sources, app_id, false,
                )
                .await
            }
        })
    }
}

pub use yezi_net::{
    check_auth_expired, check_auth_expired_with, extract_rate_limit_headers, notify_auth_expired,
    notify_rate_limit, notify_rate_limit_with, probe_and_announce_rate_limit_with,
    resolve_default_app_data_dir, shared_http_client,
};

#[cfg(all(test, yezi_desktop))]
mod tests {
    use super::*;

    #[test]
    fn embedded_seed_catalog_windows_identifiers_are_not_installer_assets() {
        let items: Vec<yezi_model::CatalogItem> =
            serde_json::from_str(config::embedded_catalog_json()).expect("seed catalog.json");
        for item in &items {
            for v in item.get_identifiers("windows") {
                assert!(
                    !crate::scanner::types::is_installer_asset_identifier(
                        &v, &item.repo, &item.name
                    ),
                    "{} identifiers[windows] 是安装包资产名而非主程序：{v}",
                    item.id
                );
            }
        }
    }

    #[test]
    fn test_resolve_default_app_data_dir() {
        let dir = resolve_default_app_data_dir();
        let s = dir.to_string_lossy();
        assert!(
            s.ends_with("com.yezi.app.preview")
                || s.ends_with(".com.yezi.app.preview")
                || s.ends_with("com.yezi.app")
                || s.ends_with(".com.yezi.app"),
            "unexpected default data dir: {s}"
        );
    }
}

#[cfg(test)]
mod quota_consistency_tests;

mod quota_writer;
