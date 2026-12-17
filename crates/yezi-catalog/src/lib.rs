//! YeZi Layer 3 全平台目录与远端数据源域（ADR-0037）：
//! 聚合收录库管理与 GitHub 拉取（`github`）、图标管线（`icons`）、详情/卡片仓储编排（`repositories`）、
//! OAuth 凭据与 Star（`oauth`）、广场（`launchpad`）、趋势榜（`trends`）与推荐画像远端同步（`recommend`）。
//! 零 UI 依赖、零桌面系统依赖，供桌面端与未来移动端共享。

pub(crate) use yezi_assets as release_assets;
pub(crate) use yezi_db as db;
pub(crate) use yezi_db::error;
pub(crate) use yezi_model::date_utils;
pub(crate) use yezi_model::models;
pub(crate) use yezi_model::{evict_oldest_by_order, now_secs, sha256_digest_hex};
pub(crate) use yezi_net::{
    check_auth_expired, check_auth_expired_with, config, events, forge, log_support, mirror,
    notify_auth_expired, notify_rate_limit, notify_rate_limit_with, proxy, shared_http_client,
    z_log, RuntimeSignals,
};

#[cfg(test)]
pub(crate) use yezi_net::test_support;

pub use error::{AppError, AppErrorKind, AppResult};

pub mod github;
pub mod icons;
pub mod launchpad;
pub mod oauth;
pub mod recommend;
pub mod repositories;
pub mod trends;

use crate::db::Database;
use crate::github::CatalogService;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `yezi-catalog` 编排层所需的最小宿主能力契约（由 `yezi-core::AppState` 实现，单测中可注入轻量桩）。
pub trait CatalogHost: Sync {
    fn db_handle(&self) -> &Arc<Mutex<Database>>;
    fn catalog(&self) -> &CatalogService;
    fn mirror(&self) -> &Mutex<crate::mirror::MirrorManager>;
    fn github_token_slot(&self) -> &Mutex<Option<String>>;
    fn icons_dir(&self) -> PathBuf;
    fn signals(&self) -> &RuntimeSignals;
    /// Desktop callers supply passive host facts. Other embedders need no
    /// platform APIs or emulation assumptions.
    fn asset_target_host(&self) -> yezi_assets::TargetHost {
        yezi_assets::TargetHost::current()
    }

    /// 集中收敛 `db.lock()` 样板（含毒锁映射）。
    fn db(&self) -> Result<std::sync::MutexGuard<'_, Database>, String> {
        self.db_handle().lock().map_err(|e| e.to_string())
    }

    /// 获取当前生效的 GitHub API 访问令牌（OAuth 登录令牌优先，其次主机令牌）。
    fn active_github_token(&self) -> Option<String> {
        if let Some(tok) = self
            .github_token_slot()
            .lock()
            .ok()
            .and_then(|t| t.as_deref().map(str::trim).map(str::to_string))
            .filter(|t| !t.is_empty())
        {
            return Some(tok);
        }
        let db = self.db().ok()?;
        crate::oauth::resolve_github_token(&db, self.github_token_slot())
    }

    /// 401 统一收敛（通知 + warn 日志），返回是否命中过期。
    fn check_auth_expired(&self, status: u16, ctx: &str) -> bool {
        check_auth_expired_with(Some(self.signals()), status, ctx)
    }

    /// 上报响应头中的速率限制配额到本实例工作协程。
    fn notify_rate_limit(&self, host: &str, headers: &reqwest::header::HeaderMap) {
        notify_rate_limit_with(Some(self.signals()), host, headers);
    }
}

impl<T: CatalogHost + Send + ?Sized> CatalogHost for Arc<T> {
    fn db_handle(&self) -> &Arc<Mutex<Database>> {
        (**self).db_handle()
    }

    fn catalog(&self) -> &CatalogService {
        (**self).catalog()
    }

    fn mirror(&self) -> &Mutex<crate::mirror::MirrorManager> {
        (**self).mirror()
    }

    fn github_token_slot(&self) -> &Mutex<Option<String>> {
        (**self).github_token_slot()
    }

    fn icons_dir(&self) -> PathBuf {
        (**self).icons_dir()
    }

    fn signals(&self) -> &RuntimeSignals {
        (**self).signals()
    }

    fn asset_target_host(&self) -> yezi_assets::TargetHost {
        (**self).asset_target_host()
    }
}

#[cfg(test)]
pub(crate) struct TestCatalogHost {
    pub db: Arc<Mutex<Database>>,
    pub catalog: CatalogService,
    pub mirror: Mutex<crate::mirror::MirrorManager>,
    pub github_token: Mutex<Option<String>>,
    pub data_dir: PathBuf,
    pub signals: RuntimeSignals,
    pub asset_host: Mutex<yezi_assets::TargetHost>,
}

#[cfg(test)]
impl TestCatalogHost {
    pub(crate) fn test_with(db: Database, catalog: CatalogService) -> Self {
        let data_dir = std::env::temp_dir().join(format!("yezi-test-{}", std::process::id()));
        Self::test_with_dir(db, catalog, data_dir)
    }

    pub(crate) fn test_with_dir(db: Database, catalog: CatalogService, data_dir: PathBuf) -> Self {
        let events = Arc::new(events::EventHub::default());
        let signals = RuntimeSignals::with_hub(events);
        Self {
            db: Arc::new(Mutex::new(db)),
            catalog,
            mirror: Mutex::new(crate::mirror::MirrorManager::new()),
            github_token: Mutex::new(None),
            data_dir,
            signals,
            asset_host: Mutex::new(yezi_assets::TargetHost::current()),
        }
    }
}

#[cfg(test)]
impl CatalogHost for TestCatalogHost {
    fn asset_target_host(&self) -> yezi_assets::TargetHost {
        *self.asset_host.lock().unwrap()
    }

    fn db_handle(&self) -> &Arc<Mutex<Database>> {
        &self.db
    }

    fn catalog(&self) -> &CatalogService {
        &self.catalog
    }

    fn mirror(&self) -> &Mutex<crate::mirror::MirrorManager> {
        &self.mirror
    }

    fn github_token_slot(&self) -> &Mutex<Option<String>> {
        &self.github_token
    }

    fn icons_dir(&self) -> PathBuf {
        self.data_dir.join("icons")
    }

    fn signals(&self) -> &RuntimeSignals {
        &self.signals
    }
}
