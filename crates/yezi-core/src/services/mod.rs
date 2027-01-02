pub(crate) mod apk_download;
mod apk_inspection;
pub use apk_download::install::{
    ApkInstaller, InstallReport, InstallSnapshot, InstallTarget, StartInstall,
};
pub use apk_download::inventory::{
    ActionTarget, InstallPreview, InstallRequirements, ManageApk, Managed, PackageReport,
};
pub use apk_download::{ApkSnapshot, StartApk};
pub use apk_inspection::{ApkBlock, ApkFacts};
mod catalog_browse;
pub mod catalog_custom;
pub mod catalog_detail;
mod catalog_discover;
pub mod catalog_draft;
pub mod catalog_feed;
pub mod catalog_search;
pub mod catalog_sync;
#[cfg(yezi_desktop)]
pub(crate) mod client_update;
pub mod facades;
pub(crate) mod file_export;
pub mod forge;
pub mod history;
#[cfg(yezi_desktop)]
pub mod installer_download;
#[cfg(yezi_desktop)]
pub mod installer_install;
#[cfg(yezi_desktop)]
pub mod installer_query;
#[cfg(yezi_desktop)]
pub mod installer_uninstall;
pub mod launchpad;
pub mod network;
pub mod oauth;
mod online_search;
#[cfg(yezi_desktop)]
pub mod plugins;
mod private_file;
pub mod recommend;
#[cfg(yezi_desktop)]
pub mod scanner;
pub mod settings;
pub(crate) mod startup;
#[cfg(yezi_desktop)]
pub mod system;
pub mod trends_cache;
#[cfg(yezi_desktop)]
pub mod updates_check;
#[cfg(yezi_desktop)]
pub mod updates_rules;
#[cfg(yezi_desktop)]
pub(crate) mod window_writes;

#[cfg(all(test, yezi_desktop))]
mod self_managed_tests;
#[cfg(test)]
mod tests;

pub use catalog_browse::BrowseHome;
pub use catalog_custom::*;
pub use catalog_detail::*;
pub use catalog_discover::*;
pub use catalog_feed::*;
pub use catalog_search::*;
pub use catalog_sync::*;
pub use facades::*;
pub use file_export::{ExportFile, ExportSnapshot, SaveReceipt, StartExport};
pub use forge::*;
pub use history::*;
#[cfg(yezi_desktop)]
pub use installer_download::*;
#[cfg(yezi_desktop)]
pub use installer_install::*;
#[cfg(yezi_desktop)]
pub use installer_query::*;
#[cfg(yezi_desktop)]
pub use installer_uninstall::*;
pub use launchpad::*;
pub use network::*;
pub use oauth::*;
pub use online_search::*;
pub use recommend::*;
#[cfg(yezi_desktop)]
pub use scanner::*;
pub use settings::*;
pub use startup::StartupSnapshot;
#[cfg(yezi_desktop)]
pub use system::*;
pub use trends_cache::*;
#[cfg(yezi_desktop)]
pub use updates_check::*;
#[cfg(yezi_desktop)]
pub use updates_rules::*;

#[cfg(yezi_desktop)]
pub use crate::installer::resolve_uninstaller_command;
pub use crate::release_assets::select_best_asset;

use crate::AppState;

/// 入站 `app_id` 统一归一化守卫；未知标识直接拒绝，避免触碰 SQLite。
pub(crate) fn require_app_id(raw: &str) -> Result<String, String> {
    crate::forge::canonical_app_id(raw).ok_or_else(|| format!("无法识别的应用标识: {}", raw))
}

/// 读取全部已隐藏应用的 ID 集合（fail-closed：读取失败时向上传播错误）。
pub(crate) fn hidden_rule_ids(
    state: &AppState,
) -> Result<std::collections::HashSet<String>, String> {
    let db = state.db()?;
    let rules = db
        .get_all_rules()
        .map_err(|e| format!("读取隐藏规则失败: {}", e))?;
    Ok(rules
        .into_iter()
        .filter(|r| r.is_hidden)
        .map(|r| r.app_id)
        .collect())
}

/// 获取当前生效的 GitHub API 访问令牌（OAuth 登录令牌优先，其次主机令牌）。
pub fn resolve_active_github_token(state: &AppState) -> Option<String> {
    state.active_github_token()
}

pub(crate) fn resolve_oauth_client_id_from_db(state: &AppState) -> String {
    let override_id = state.db().ok().and_then(|db| {
        db.get_setting(crate::oauth::SETTING_OAUTH_CLIENT_ID)
            .ok()
            .flatten()
    });
    crate::oauth::resolve_oauth_client_id(override_id.as_deref())
}
