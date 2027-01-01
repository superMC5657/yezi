//! 每个运行时持有自己的 HTTP 连接池。认证信息只在 API 请求上设置，不存入共享客户端。
use crate::proxy::ProxySnapshot;
use reqwest::{Client, ClientBuilder};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolKind {
    Api,
    ForgeApiNoRedirect,
    IconCdn,
    IconCdnNoRedirect,
    Manifest,
    CatalogManifest,
    PluginEndpoint,
    TrendDirect,
    Download,
    SecureDownload,
    SelfUpdate,
    Ping,
}

type Cell = Arc<OnceLock<Result<Client, String>>>;
type Key = (PoolKind, String);
const CAP: usize = 8;
#[derive(Default)]
pub struct HttpClientRegistry {
    entries: Mutex<VecDeque<(Key, Cell)>>,
}

impl HttpClientRegistry {
    fn slot(&self, key: &Key) -> Cell {
        let mut slots = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = slots.iter().position(|(k, _)| k == key) {
            if let Some(hit) = slots.remove(i) {
                let cell = hit.1.clone();
                slots.push_back(hit);
                return cell;
            }
        }
        let cell = Cell::default();
        if slots.len() == CAP {
            slots.pop_front();
        }
        slots.push_back((key.clone(), cell.clone()));
        cell
    }
    fn get_or_build(
        &self,
        key: Key,
        build: impl FnOnce() -> Result<Client, String>,
    ) -> Result<Client, String> {
        let cell = self.slot(&key);
        let result = cell.get_or_init(build).clone();
        if result.is_err() {
            self.entries
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, c)| !Arc::ptr_eq(c, &cell));
        }
        result
    }
    pub fn client(
        &self,
        kind: PoolKind,
        snap: &ProxySnapshot,
        extra: &[String],
    ) -> Result<Client, String> {
        // signature includes the effective, normalized bypass set.
        self.get_or_build((kind, snap.signature(extra)), || {
            builder(kind, snap, extra)
                .build()
                .map_err(|e| e.to_string())
        })
    }
    #[cfg(feature = "test-support")]
    pub fn install_download_fixture(&self, snap: &ProxySnapshot, extra: &[String], client: Client) {
        self.install_fixture(PoolKind::Download, snap, extra, client);
    }
    #[cfg(feature = "test-support")]
    pub fn install_secure_download_fixture(
        &self,
        snap: &ProxySnapshot,
        extra: &[String],
        client: Client,
    ) {
        self.install_fixture(PoolKind::SecureDownload, snap, extra, client);
    }
    #[cfg(feature = "test-support")]
    fn install_fixture(
        &self,
        kind: PoolKind,
        snap: &ProxySnapshot,
        extra: &[String],
        client: Client,
    ) {
        let key = (kind, snap.signature(extra));
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(k, _)| k != &key);
        let _ = self.slot(&key).set(Ok(client));
    }
}

pub fn current() -> Arc<HttpClientRegistry> {
    crate::context::NetContext::current().clients.clone()
}

pub fn configured(kind: PoolKind, extra: &[String]) -> Result<Client, String> {
    configured_for(&crate::context::NetContext::current(), kind, extra)
}

pub(crate) fn configured_for(
    net: &crate::context::NetContext,
    kind: PoolKind,
    extra: &[String],
) -> Result<Client, String> {
    net.clients.client(kind, &net.proxy.snapshot(), extra)
}
pub fn api_request_timeout() -> Duration {
    crate::config::api_timeout_or(Duration::from_secs(12))
}

fn builder(kind: PoolKind, snap: &ProxySnapshot, extra: &[String]) -> ClientBuilder {
    use crate::forge::http::{BROWSER_UA_VALUE, USER_AGENT_VALUE};
    let base = Client::builder().connect_timeout(crate::config::connect_timeout());
    let b = match kind {
        PoolKind::Api | PoolKind::ForgeApiNoRedirect | PoolKind::IconCdn | PoolKind::IconCdnNoRedirect => {
            // Raw-client consumers inherit the configured API deadline. An explicit
            // request deadline overrides it without changing the connection pool.
            let base = base
                .timeout(api_request_timeout())
                .tcp_keepalive(Duration::from_secs(60))
                .pool_max_idle_per_host(20)
                .pool_idle_timeout(Duration::from_secs(90));
            if matches!(kind, PoolKind::ForgeApiNoRedirect | PoolKind::IconCdnNoRedirect) {
                base.user_agent(USER_AGENT_VALUE).redirect(reqwest::redirect::Policy::none()).referer(false)
            } else if kind == PoolKind::Api {
                base.user_agent(USER_AGENT_VALUE)
            } else {
                base.redirect(reqwest::redirect::Policy::limited(10))
            }
        }
        PoolKind::Manifest | PoolKind::CatalogManifest => {
            let base = base
                .pool_max_idle_per_host(10)
                .tcp_keepalive(Duration::from_secs(60));
            if kind == PoolKind::CatalogManifest {
                base.redirect(reqwest::redirect::Policy::none()).referer(false)
            } else {
                base
            }
        }
        PoolKind::PluginEndpoint => base
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .referer(false),
        PoolKind::TrendDirect => base.user_agent(BROWSER_UA_VALUE),
        PoolKind::Download | PoolKind::SecureDownload => base
            .https_only(kind == PoolKind::SecureDownload)
            .referer(kind != PoolKind::SecureDownload)
            .user_agent(concat!(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) YeZi/",
                env!("CARGO_PKG_VERSION")
            ))
            .tcp_keepalive(Duration::from_secs(15)),
        PoolKind::SelfUpdate => base.user_agent(USER_AGENT_VALUE).tcp_keepalive(Duration::from_secs(15)),
        PoolKind::Ping => base.user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Safari/537.36"),
    };
    crate::proxy::apply_proxy_snapshot(b, snap, extra)
}
#[cfg(feature = "test-support")]
pub fn download_fixture_builder(snap: &ProxySnapshot, extra: &[String]) -> ClientBuilder {
    builder(PoolKind::Download, snap, extra)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deadlines_share_transport_but_kinds_routes_and_instances_do_not() {
        let reg = HttpClientRegistry::default();
        let snap = ProxySnapshot::direct();
        let key = (PoolKind::Api, snap.signature(&[]));
        let mut builds = 0;
        for ms in [1500, 12000, 1500] {
            let c = reg
                .get_or_build(key.clone(), || {
                    builds += 1;
                    builder(PoolKind::Api, &snap, &[])
                        .build()
                        .map_err(|e| e.to_string())
                })
                .unwrap();
            let req = c
                .get("http://127.0.0.1/")
                .timeout(Duration::from_millis(ms))
                .build()
                .unwrap();
            assert_eq!(req.timeout(), Some(&Duration::from_millis(ms)));
        }
        assert_eq!(builds, 1);
        let first = reg.slot(&key);
        let proxied = crate::test_support::proxied_snapshot("http://127.0.0.1:8181");
        for kind in [
            PoolKind::IconCdn,
            PoolKind::Manifest,
            PoolKind::CatalogManifest,
            PoolKind::Download,
            PoolKind::SelfUpdate,
            PoolKind::TrendDirect,
            PoolKind::Ping,
        ] {
            let other = reg.slot(&(kind, snap.signature(&[])));
            assert!(!Arc::ptr_eq(&first, &other));
        }
        assert!(Arc::ptr_eq(&first, &reg.slot(&key)));
        let route = reg.slot(&(PoolKind::Api, proxied.signature(&[])));
        assert!(!Arc::ptr_eq(&first, &route));
        let bypass = reg.slot(&(PoolKind::Api, proxied.signature(&["mirror.example".into()])));
        assert!(!Arc::ptr_eq(&route, &bypass));
        assert!(Arc::ptr_eq(&first, &reg.slot(&key)));
        assert!(!Arc::ptr_eq(
            &first,
            &HttpClientRegistry::default().slot(&key)
        ));
        assert_eq!(reg.entries.lock().unwrap().len(), CAP);
    }
    #[test]
    fn avatar_transport_is_separate_from_api_and_redirecting_cdn_clients() {
        let reg = HttpClientRegistry::default();
        let snap = ProxySnapshot::direct();
        let slot = |kind| reg.slot(&(kind, snap.signature(&[])));
        let avatar = slot(PoolKind::IconCdnNoRedirect);
        for other in [
            PoolKind::Api,
            PoolKind::ForgeApiNoRedirect,
            PoolKind::IconCdn,
        ] {
            assert!(!Arc::ptr_eq(&avatar, &slot(other)));
        }
        assert!(Arc::ptr_eq(&avatar, &slot(PoolKind::IconCdnNoRedirect)));
    }

    #[tokio::test]
    async fn runtime_scopes_share_only_their_own_registry() {
        let make = || crate::RuntimeSignals::with_hub(Arc::new(crate::events::EventHub::new(2)));
        let (a, b) = (make(), make());
        a.scope(async {
            let outer = current();
            assert!(Arc::ptr_eq(&outer, &a.net.clients));
            b.scope(async {
                assert!(Arc::ptr_eq(&current(), &b.net.clients));
                assert!(!Arc::ptr_eq(&outer, &current()));
            })
            .await;
            assert!(Arc::ptr_eq(&outer, &current()));
        })
        .await;
    }
    #[test]
    fn build_does_not_hold_lru_lock_or_cache_failures() {
        let r = HttpClientRegistry::default();
        let k = (PoolKind::Api, String::new());
        assert!(r
            .get_or_build(k.clone(), || {
                assert!(r.entries.try_lock().is_ok());
                Err("fixture".into())
            })
            .is_err());
        assert!(r
            .get_or_build(k, || Client::builder()
                .no_proxy()
                .build()
                .map_err(|e| e.to_string()))
            .is_ok());
    }
}
