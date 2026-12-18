//! Catalog state shared by one application instance, not by the OS process.
use crate::github::{asset_fetch::AssetCacheState, readme_fetch::ReadmeMemo};
use crate::icons::{LaneGenerations, QuotaThrottle};
use crate::request_scope::CredentialKey;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use yezi_net::singleflight::FlightRegistry;

tokio::task_local! { static CATALOG: Arc<CatalogContext>; }

pub struct CatalogContext {
    pub icon_lanes: Arc<LaneGenerations>,
    pub(crate) flights: FlightRegistry,
    pub(crate) doforce_cache: crate::trends::service::DoforceCache,
    pub(crate) readme: ReadmeMemo,
    pub(crate) assets: Arc<AssetCacheState>,
    pub(crate) icon_quota: QuotaThrottle,
    pub(crate) probe_branches: Mutex<HashMap<(CredentialKey, String), String>>,
}

impl Default for CatalogContext {
    fn default() -> Self {
        Self {
            icon_lanes: Arc::default(),
            flights: FlightRegistry::default(),
            doforce_cache: Default::default(),
            readme: ReadmeMemo::default(),
            assets: Arc::default(),
            icon_quota: QuotaThrottle::new(25, u64::MAX, Some(std::time::Duration::from_secs(300))),
            probe_branches: Mutex::default(),
        }
    }
}

impl CatalogContext {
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
