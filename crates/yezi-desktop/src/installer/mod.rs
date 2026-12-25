pub mod actions;
mod activity;
mod approval;
mod blocking_io;
#[cfg(any(target_os = "macos", all(unix, test)))]
mod bundle;
pub mod capabilities;
pub mod coordination;
#[cfg(any(target_os = "linux", test))]
mod deb;
#[cfg(all(target_os = "linux", feature = "deb-fixture"))]
#[doc(hidden)]
pub use deb::sandbox::DebSandbox;
#[cfg(target_os = "linux")]
pub use deb::{
    import_evidence as deb_import_evidence, prepare_entry_selection as prepare_deb_entry_selection,
    scanner_choices as deb_scanner_choices,
};
mod appx_receipt;
pub mod download;
pub mod downloader_http;
pub mod downloader_progress;
pub mod engine;
mod host_execution;
pub use host_execution::local_target_host;
mod external_check;
mod external_identity;
pub mod inplace;
pub mod leftovers;
pub mod managed;
pub mod node_pm;
pub mod paths;
pub mod pe_sniff;
pub mod plan;
pub mod platform;
pub mod portable;
mod protected;
mod publication;
mod recovery;
mod review;
pub mod rpm_deployment;
pub mod single_file;
pub mod startup;
mod terminal;
pub mod tools;
pub mod uninstall;
pub mod version_probe;
#[cfg(any(windows, test))]
mod windows_path;

#[cfg(all(test, target_os = "linux"))]
mod offload_tests;
#[cfg(test)]
mod tests;

pub use approval::InstallFailure;
pub use download::DownloadAssetResult;
pub use downloader_http::{
    download_with_progress, download_with_progress_cancellable, download_with_progress_tracked,
    with_download_attempt, DownloadRegistry, DownloadRequest, DOWNLOAD_CANCELLED_MARKER,
};
pub use engine::{InstallEngine, InstallLockRegistry, InstallRequest};
pub use external_check::{ensure_no_pending_external, pending_inventory_ids};
pub use paths::{
    default_download_dir, default_portable_base_dir, expand_env_path, portable_dir_name,
    resolve_uninstaller_command, sanitize_shortcut_name,
};
pub use uninstall::parse_uninstaller_command;
pub type UninstallerSource = fn(&str, &str, &str, Option<&str>) -> Option<String>;
pub use yezi_model::models::DownloadTask;

const SELF_MANAGED_INSTALL: &str =
    "此程序由它自己更新。要改由 YeZi 安装，请先在「我的应用」中取消管理";
const SELF_MANAGED_UNINSTALL: &str =
    "此程序不由 YeZi 安装，请按它自己的方式卸载；只想从列表移除时，请选择「取消管理」";

/// 安装/下载/卸载/版本探测引擎所需的宿主状态契约（由 `yezi-core::AppState` 实现，测试可用内存桩实现）。
pub trait InstallerHost: Sync {
    #[cfg(test)]
    fn after_install_publication(&self, _app: &str, _path: &std::path::Path) {}

    #[cfg(all(test, unix))]
    fn bundle_test_root(&self) -> Option<&std::path::Path> {
        None
    }

    #[cfg(all(feature = "deb-fixture", target_os = "linux"))]
    fn deb_test_system(&self) -> Option<std::sync::Arc<DebSandbox>> {
        None
    }

    fn install_environment(&self) -> capabilities::InstallEnvironment {
        self.install_environment_probe()()
    }
    fn install_environment_probe(&self) -> capabilities::EnvironmentProbe {
        #[cfg(all(feature = "deb-fixture", target_os = "linux"))]
        if let Some(sandbox) = self.deb_test_system() {
            return Box::new(move || capabilities::InstallEnvironment {
                deb_tools: true,
                pkexec: true,
                deb_removal_helper: true,
                foreign_deb_arches: std::fs::read_to_string(
                    sandbox.root_path().join("var/lib/dpkg/arch"),
                )
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect(),
                ..Default::default()
            });
        }
        capabilities::local_probe()
    }
    #[cfg(windows)]
    fn windows_discovery(&self) -> bool {
        false
    }
    fn desktop_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
    fn package_probe(&self) -> fn(&str) -> Option<Option<AssetKind>> {
        |_| None
    }
    #[cfg(all(test, target_os = "linux"))]
    fn deb_fixture(&self) -> Option<std::sync::Arc<deb::consent::Fixture>> {
        None
    }
    /// Only the desktop runtime opts into native discovery. Fixtures never fall
    /// back to a matching product on the host.
    fn uninstaller_source(&self) -> UninstallerSource {
        |_, _, _, _| None
    }
    fn history_db(&self) -> Option<std::sync::Arc<std::sync::Mutex<yezi_db::Database>>> {
        None
    }
    fn installer_data_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
    fn db(&self) -> Result<std::sync::MutexGuard<'_, yezi_db::Database>, String>;
    fn mirror(&self) -> &std::sync::Mutex<yezi_net::mirror::MirrorManager>;
    fn downloads(&self) -> &DownloadRegistry;
    fn install_locks(&self) -> &InstallLockRegistry;
    fn get_catalog_item(&self, app_id: &str) -> Option<yezi_model::CatalogItem>;
    /// 拉取或条件重验应用详情（由 `yezi-core::AppState` 委托给 `repositories::detail_service`）。
    fn resolve_detail<'a>(
        &'a self,
        app_id: &'a str,
        revalidate: bool,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<yezi_model::models::AppDetail, String>>
                + Send
                + 'a,
        >,
    >;
}

#[cfg(test)]
pub(crate) struct TestInstallerHost {
    pub after_publication: fn(&TestInstallerHost, &str, &std::path::Path),
    #[cfg(unix)]
    pub bundle_root: Option<std::path::PathBuf>,
    #[cfg(target_os = "linux")]
    pub deb: Option<std::sync::Arc<deb::consent::Fixture>>,
    #[cfg(target_os = "linux")]
    pub package_probe: fn(&str) -> Option<Option<AssetKind>>,
    pub uninstaller_source: UninstallerSource,
    pub data_dir: Option<std::path::PathBuf>,
    pub db: std::sync::Arc<std::sync::Mutex<yezi_db::Database>>,
    pub mirror: std::sync::Mutex<yezi_net::mirror::MirrorManager>,
    pub downloads: DownloadRegistry,
    pub install_locks: InstallLockRegistry,
    pub catalog_items: std::collections::HashMap<String, yezi_model::CatalogItem>,
}

#[cfg(test)]
impl TestInstallerHost {
    pub(crate) fn new(db: yezi_db::Database) -> Self {
        Self {
            after_publication: |_, _, _| (),
            #[cfg(unix)]
            bundle_root: None,
            #[cfg(target_os = "linux")]
            deb: None,
            #[cfg(target_os = "linux")]
            package_probe: |_| None,
            uninstaller_source: |_, _, _, _| None,
            data_dir: None,
            db: std::sync::Arc::new(std::sync::Mutex::new(db)),
            mirror: std::sync::Mutex::new(yezi_net::mirror::MirrorManager::new()),
            downloads: DownloadRegistry::new(),
            install_locks: InstallLockRegistry::new(),
            catalog_items: std::collections::HashMap::new(),
        }
    }
}

#[cfg(test)]
impl InstallerHost for TestInstallerHost {
    fn after_install_publication(&self, app: &str, path: &std::path::Path) {
        (self.after_publication)(self, app, path);
    }

    #[cfg(unix)]
    fn bundle_test_root(&self) -> Option<&std::path::Path> {
        self.bundle_root.as_deref()
    }

    fn install_environment_probe(&self) -> capabilities::EnvironmentProbe {
        #[cfg(target_os = "linux")]
        if self.deb.is_some() {
            return Box::new(|| capabilities::InstallEnvironment {
                deb_tools: true,
                pkexec: true,
                deb_removal_helper: true,
                ..Default::default()
            });
        }
        capabilities::local_probe()
    }

    #[cfg(target_os = "linux")]
    fn deb_fixture(&self) -> Option<std::sync::Arc<deb::consent::Fixture>> {
        self.deb.clone()
    }
    #[cfg(target_os = "linux")]
    fn package_probe(&self) -> fn(&str) -> Option<Option<AssetKind>> {
        self.package_probe
    }
    fn uninstaller_source(&self) -> UninstallerSource {
        self.uninstaller_source
    }
    fn history_db(&self) -> Option<std::sync::Arc<std::sync::Mutex<yezi_db::Database>>> {
        Some(self.db.clone())
    }
    fn desktop_dir(&self) -> Option<std::path::PathBuf> {
        self.data_dir.as_ref().map(|p| p.join("Desktop"))
    }
    fn installer_data_dir(&self) -> Option<std::path::PathBuf> {
        self.data_dir.clone()
    }
    fn db(&self) -> Result<std::sync::MutexGuard<'_, yezi_db::Database>, String> {
        self.db.lock().map_err(|e| e.to_string())
    }
    fn mirror(&self) -> &std::sync::Mutex<yezi_net::mirror::MirrorManager> {
        &self.mirror
    }
    fn downloads(&self) -> &DownloadRegistry {
        &self.downloads
    }
    fn install_locks(&self) -> &InstallLockRegistry {
        &self.install_locks
    }
    fn get_catalog_item(&self, app_id: &str) -> Option<yezi_model::CatalogItem> {
        let key = yezi_model::canonical_lookup_id(app_id);
        self.catalog_items.get(&key).cloned()
    }
    fn resolve_detail<'a>(
        &'a self,
        app_id: &'a str,
        _revalidate: bool,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<yezi_model::models::AppDetail, String>>
                + Send
                + 'a,
        >,
    > {
        let id = app_id.to_string();
        Box::pin(async move {
            let db = self.db()?;
            db.get_app_detail(&id, None)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("未找到应用详情缓存: {id}"))
        })
    }
}

/// 同步阻塞闭包卸到 Tokio 阻塞线程池（注册表枚举、文件系统探测、解压、进程启动等）。
pub async fn run_blocking<T, F>(f: F) -> crate::AppResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let guard = coordination::current_guard();
    let stages = blocking_io::current_stages();
    tokio::task::spawn_blocking(move || {
        let _lifetime = (guard, stages);
        f()
    })
    .await
    .map_err(|e| crate::AppError::new(e.to_string()))
}

pub use yezi_model::models::{InstallMode, InstallPlacement, InstallScope};
pub use yezi_model::AssetKind;

/// 外部包管理器类型（识别后禁止 YeZi 盲目覆写其受管目录或软链）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalPmKind {
    Scoop,
    Homebrew,
    Flatpak,
    Snap,
    Nix,
}

impl ExternalPmKind {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Scoop => "Scoop",
            Self::Homebrew => "Homebrew",
            Self::Flatpak => "Flatpak",
            Self::Snap => "Snap",
            Self::Nix => "Nix",
        }
    }
}
