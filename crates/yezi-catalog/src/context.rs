//! Catalog state shared by one application instance, not by the OS process.
use crate::github::{asset_fetch::AssetCacheState, readme_fetch::ReadmeMemo};
use crate::icons::{LaneGenerations, QuotaThrottle};
use crate::request_scope::CredentialKey;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use yezi_net::singleflight::FlightRegistry;

tokio::task_local! { static CATALOG: Arc<CatalogContext>; }

pub struct CatalogContext {
    /// 同一客户端的趋势分组、平台分组与逐仓回退共用网络上限。
    pub repo_slots: tokio::sync::Semaphore,
    pub(crate) metrics: crate::github::metrics::RequestMetrics,
    pub(crate) graphql_retry: Mutex<Option<(CredentialKey, tokio::time::Instant)>>,
    /// 仅抑制当前凭据会话中失败仓库的自动补查，不作为平台事实。
    pub(crate) platform_failures: Mutex<(Option<CredentialKey>, HashSet<String>)>,
    pub(crate) list_cursors: crate::github::list_page::ListCursors,
    pub icon_lanes: Arc<LaneGenerations>,
    pub(crate) flights: FlightRegistry,
    pub(crate) doforce_cache: crate::trends::service::DoforceCache,
    pub(crate) readme: ReadmeMemo,
    pub(crate) assets: Arc<AssetCacheState>,
    pub(crate) icon_quota: QuotaThrottle,
    icon_publications: Arc<tokio::sync::RwLock<()>>,
    pub(crate) probe_branches: Mutex<HashMap<(CredentialKey, String), String>>,
}

impl Default for CatalogContext {
    fn default() -> Self {
        Self {
            repo_slots: tokio::sync::Semaphore::new(crate::github::repo_batch::REPO_CONCURRENCY),
            metrics: Default::default(),
            graphql_retry: Mutex::default(),
            platform_failures: Mutex::default(),
            list_cursors: Default::default(),
            icon_lanes: Arc::default(),
            flights: FlightRegistry::default(),
            doforce_cache: Default::default(),
            readme: ReadmeMemo::default(),
            assets: Arc::default(),
            icon_quota: QuotaThrottle::new(25, u64::MAX, Some(std::time::Duration::from_secs(300))),
            icon_publications: Arc::default(),
            probe_branches: Mutex::default(),
        }
    }
}

impl CatalogContext {
    /// Keep the guard from cache lookup or disk publication through the
    /// selection/metadata commit. A clone can follow already-started I/O.
    pub(crate) async fn icon_publication(&self) -> Arc<tokio::sync::OwnedRwLockReadGuard<()>> {
        Arc::new(self.icon_publications.clone().read_owned().await)
    }

    pub(crate) fn icon_publication_gate(&self) -> Arc<tokio::sync::RwLock<()>> {
        Arc::clone(&self.icon_publications)
    }

    /// Prune only when no file write or manual selection is in progress.
    /// Never queue an exclusive waiter ahead of a writer's nested publish.
    pub fn try_begin_icon_sweep(&self) -> Option<tokio::sync::OwnedRwLockWriteGuard<()>> {
        self.icon_publication_gate().try_write_owned().ok()
    }

    pub async fn scope<F: std::future::Future>(self: &Arc<Self>, future: F) -> F::Output {
        CATALOG.scope(self.clone(), future).await
    }

    pub(crate) fn scoped() -> Option<Arc<Self>> {
        CATALOG.try_with(Clone::clone).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ReadmeVariant;

    #[test]
    fn clearing_one_catalog_memo_preserves_the_other_catalogs_public_entry() {
        const ID: &str = "fixture/project";
        let first = CatalogContext::default();
        let second = CatalogContext::default();
        for (catalog, markdown) in [(&first, "# Public first"), (&second, "# Public second")] {
            catalog.readme.store_readme_variants_memo(
                ID,
                &[ReadmeVariant {
                    lang: "en-US".into(),
                    path: "README.md".into(),
                    markdown: markdown.into(),
                }],
                3600,
            );
        }

        first.readme.clear_readme_memo_caches();
        assert!(first
            .readme
            .cached_readme_variants_since(ID, 3600, None)
            .is_none());
        assert_eq!(
            second
                .readme
                .cached_readme_variants_since(ID, 3600, None)
                .unwrap()[0]
                .markdown,
            "# Public second"
        );
    }
}
