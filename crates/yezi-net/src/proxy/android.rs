//! Android pushes facts into the owning runtime. No proxy URL is sent to the WebView.
use super::{lock_cache, normalize_bypass_entry, ProxyMonitor, ProxySnapshot, ProxySource};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct AndroidNetwork {
    pub sequence: u64,
    pub network: u64,
    pub proxy: AndroidProxy,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AndroidProxy {
    Direct,
    Unavailable,
    Manual {
        host: String,
        port: u16,
        exclusions: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidProxyStatus {
    Direct,
    System,
    Unavailable,
}

pub(super) struct Route {
    sequence: u64,
    network: u64,
    epoch: u64,
    status: AndroidProxyStatus,
    pub(super) snapshot: ProxySnapshot,
}

fn endpoint(host: &str, port: u16) -> Option<String> {
    if port == 0 || host.is_empty() {
        return None;
    }
    let host = if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        format!("[{ip}]")
    } else {
        if host.contains(['/', '\\', '@', '?', '#', '%'])
            || host.chars().any(|c| c.is_whitespace() || c.is_control())
            || (host.contains(':') && !host.ends_with(']'))
        {
            return None;
        }
        host.to_owned()
    };
    let url = reqwest::Url::parse(&format!("http://{host}:{port}")).ok()?;
    let canonical = url.host_str()?;
    if !canonical.starts_with('[')
        && canonical.trim_end_matches('.').split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(url.to_string())
}

impl AndroidProxy {
    fn resolve(self) -> (AndroidProxyStatus, ProxySnapshot) {
        use AndroidProxyStatus::*;
        match self {
            Self::Direct => (Direct, ProxySnapshot::direct()),
            Self::Unavailable => (Unavailable, ProxySnapshot::direct()),
            Self::Manual {
                host,
                port,
                exclusions,
            } => {
                let Some(url) = endpoint(&host, port) else {
                    return (Unavailable, ProxySnapshot::direct());
                };
                let mut bypass = Vec::new();
                for item in exclusions.iter().filter(|e| !e.trim().is_empty()) {
                    if item.contains([',', '@', '/', '\\']) {
                        return (Unavailable, ProxySnapshot::direct());
                    }
                    let Some(value) = normalize_bypass_entry(item) else {
                        return (Unavailable, ProxySnapshot::direct());
                    };
                    bypass.push(value);
                }
                (
                    System,
                    ProxySnapshot {
                        all: Some(url),
                        no_proxy_entries: bypass,
                        ..Default::default()
                    },
                )
            }
        }
    }
}

impl ProxyMonitor {
    pub(crate) fn android_snapshot(&self) -> Option<(u64, ProxySnapshot)> {
        lock_cache(&self.cache)
            .android
            .as_ref()
            .map(|route| (route.epoch, route.snapshot.clone()))
    }

    pub(crate) fn android_route(&self) -> (u64, AndroidProxyStatus) {
        lock_cache(&self.cache)
            .android
            .as_ref()
            .map_or((0, AndroidProxyStatus::Unavailable), |route| {
                (route.epoch, route.status)
            })
    }

    pub(crate) fn push_android(&self, facts: AndroidNetwork) -> bool {
        let (status, mut snapshot) = facts.proxy.resolve();
        let mut guard = lock_cache(&self.cache);
        let mut epoch = 1;
        if let Some(prev) = guard.android.as_mut() {
            if prev.sequence >= facts.sequence {
                return false;
            }
            prev.sequence = facts.sequence;
            snapshot.source = prev.snapshot.source;
            if facts.network == prev.network && status == prev.status && snapshot == prev.snapshot {
                return false;
            }
            epoch = prev.epoch + 1;
        }
        snapshot.source = ProxySource::Android(epoch);
        if let Some(previous) = guard
            .android
            .as_ref()
            .map(|route| &route.snapshot)
            .or(guard.snap.as_ref())
        {
            super::log_proxy_change(previous, &snapshot);
        }
        guard.android = Some(Route {
            sequence: facts.sequence,
            network: facts.network,
            status,
            epoch,
            snapshot,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        client_registry::{configured_for, PoolKind},
        events::EventHub,
        executor::{HttpExecutor, HttpRequestSpec},
        mirror::MirrorManager,
        signals::QuotaAttempt,
        test_support::{serve, Reply},
        RuntimeSignals,
    };
    use std::sync::Arc;

    fn facts(sequence: u64, proxy: AndroidProxy) -> AndroidNetwork {
        AndroidNetwork {
            sequence,
            network: 11,
            proxy,
        }
    }

    fn manual(host: &str, port: u16) -> AndroidProxy {
        AndroidProxy::Manual {
            host: host.to_owned(),
            port,
            exclusions: vec!["*.intranet.example".into()],
        }
    }

    fn loopback_proxy(base: &str) -> AndroidProxy {
        manual(
            "127.0.0.1",
            reqwest::Url::parse(base).unwrap().port().unwrap(),
        )
    }

    #[test]
    fn invalid_and_pac_are_distinct_from_direct_and_do_not_echo_credentials() {
        for proxy in [
            AndroidProxy::Unavailable,
            manual("proxy", 0),
            manual("fixture:secret@proxy.example", 3128),
            manual("bad/name", 3128),
            manual("proxy.example:123", 3128),
        ] {
            let (status, snap) = proxy.resolve();
            assert_eq!(status, AndroidProxyStatus::Unavailable);
            assert!(!snap.has_proxy());
            assert!(!snap.summary().contains("secret"));
        }
        assert_eq!(AndroidProxy::Direct.resolve().0, AndroidProxyStatus::Direct);
        assert_eq!(
            manual("::1", 3128).resolve().1.all.as_deref(),
            Some("http://[::1]:3128/")
        );
    }

    #[tokio::test]
    async fn native_changes_retire_pools_and_only_the_mirror_host_bypasses() {
        let first = serve(|_| Reply::ok("first")).await;
        let second = serve(|_| Reply::ok("second")).await;
        let mirror = serve(|_| Reply::ok("mirror")).await;
        let signals = RuntimeSignals::with_hub(Arc::new(EventHub::default()));
        let switch =
            |seq, base: &str| signals.update_android_network(facts(seq, loopback_proxy(base)));
        let route = || signals.net().proxy.snapshot();
        let net = signals.net();
        let get = |kind, url| async move {
            configured_for(net, kind, &[])
                .unwrap()
                .get(url)
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap()
        };
        assert!(switch(1, &first.base));
        assert_eq!(route().summary(), "android(127.0.0.1)");
        let original = route().signature(&[]);
        assert!(original.contains(".intranet.example"));
        let mut manager = MirrorManager::new();
        let github = "http://github.invalid/o/r/releases/download/1/a.apk";
        assert_eq!(get(PoolKind::Download, github).await, "first");
        manager.set_active_mirror("https://mirror.invalid");
        let cb = "http://codeberg.invalid/download.apk";
        let file = manager.rewrite_installer_asset_url_resolved(cb);
        assert_eq!(file.url, cb);
        assert_eq!(get(PoolKind::Download, cb).await, "first");
        let rewritten = manager.rewrite_installer_asset_url_resolved(
            "https://github.com/o/r/releases/download/1/a.apk",
        );
        assert_eq!(rewritten.bypass_hosts(), ["mirror.invalid"]);
        let local = mirror
            .base
            .strip_prefix("http://")
            .unwrap()
            .parse()
            .unwrap();
        let client = super::super::apply_proxy_snapshot(
            reqwest::Client::builder().resolve("mirror.invalid", local),
            &route(),
            &rewritten.bypass_hosts(),
        )
        .build()
        .unwrap();
        assert_eq!(
            client
                .get("http://mirror.invalid/a.apk")
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "mirror"
        );
        assert!(switch(2, &second.base));
        assert!(!switch(3, &second.base));
        assert!(!switch(1, &first.base));
        signals.net().proxy.invalidate();
        assert_eq!(get(PoolKind::Download, github).await, "second");
        let old = reqwest::Client::builder()
            .no_proxy()
            .resolve("github.invalid", crate::test_support::dead_addr())
            .build()
            .unwrap();
        // Start on the injected, unreachable transport. Register the native
        // route after its first poll, so recovery requires an actual D7 retry.
        let joining = RuntimeSignals::with_hub(Arc::default());
        let headers = Default::default();
        let (recovered, ()) = tokio::join!(
            biased;
            joining.scope(HttpExecutor::get_with_client(
                HttpRequestSpec::api_get(),
                &old,
                github,
                &headers,
                |_| {},
            )),
            async {
                assert!(joining.update_android_network(facts(1, loopback_proxy(&second.base))));
            }
        );
        assert_eq!(recovered.retries, 1);
        assert_eq!(recovered.result.unwrap().body, b"second");
        assert!(switch(4, &first.base));
        assert_ne!(route().signature(&[]), original);
        assert!(signals.update_android_network(facts(5, AndroidProxy::Direct)));
        assert!(!route().has_proxy());
        let first_direct = route().signature(&[]);
        assert!(signals.update_android_network(AndroidNetwork {
            network: 12,
            ..facts(6, AndroidProxy::Direct)
        }));
        assert_ne!(route().signature(&[]), first_direct);
    }

    #[tokio::test]
    async fn reused_api_clients_and_retries_bind_quotas_to_the_current_android_route() {
        let first = serve(|request| {
            let reply = if request.contains("/retry ") {
                Reply::status("503 Service Unavailable")
            } else {
                Reply::ok("old")
            };
            reply
                .header("x-ratelimit-limit", "60")
                .header("x-ratelimit-remaining", "2")
        })
        .await;
        let second = serve(|_| {
            Reply::ok("new")
                .header("x-ratelimit-limit", "60")
                .header("x-ratelimit-remaining", "41")
        })
        .await;
        let signals = RuntimeSignals::with_hub(Arc::default());
        let switch = |seq, base: &str| {
            assert!(signals.update_android_network(facts(seq, loopback_proxy(base))))
        };
        let remaining = || signals.quota_snapshot(|| None).unwrap()[0].rate_limit_remaining;
        let spec = HttpRequestSpec {
            observe_host_quota: Some("github.com"),
            ..HttpRequestSpec::api_get()
        };
        switch(1, &first.base);
        let client = configured_for(signals.net(), spec.pool, &[]).unwrap();
        let headers = Default::default();
        let release = signals
            .scope(HttpExecutor::get_with_client(
                spec,
                &client,
                "http://github.invalid/release",
                &headers,
                |_| {},
            ))
            .await;
        assert_eq!(release.result.unwrap().body, b"old");
        assert_eq!(remaining(), Some(2));

        // A detail lookup retains the API client between release and README.
        switch(2, &second.base);
        let readme = signals
            .scope(HttpExecutor::get_with_client(
                spec,
                &client,
                "http://github.invalid/readme",
                &headers,
                |_| {},
            ))
            .await;
        assert_eq!(readme.retries, 0);
        assert_eq!(readme.result.unwrap().body, b"new");
        assert_eq!(remaining(), Some(41));
        assert_eq!((first.hits(), second.hits()), (1, 1));

        switch(3, &first.base);
        let retry = signals
            .scope(HttpExecutor::get_with_client(
                spec,
                &client,
                "http://github.invalid/retry",
                &headers,
                |response| {
                    if response.status().as_u16() == 503 {
                        switch(4, &second.base);
                    }
                },
            ))
            .await;
        assert_eq!(retry.retries, 1);
        assert_eq!(retry.result.unwrap().body, b"new");
        assert_eq!(remaining(), Some(41));
        assert_eq!((first.hits(), second.hits()), (2, 2));
    }

    #[test]
    fn first_route_and_reopened_sessions_ignore_unscoped_quota_writes() {
        use yezi_model::models::{HostQuotaEvent, QuotaResource};
        let (tx, mut writes) = tokio::sync::mpsc::unbounded_channel();
        let (auth, _) = tokio::sync::mpsc::unbounded_channel();
        let signals = RuntimeSignals::with_channels(Arc::default(), tx, auth);
        let legacy = HostQuotaEvent {
            host: "github.com".into(),
            resource: QuotaResource::Core,
            rate_limit_remaining: Some(40),
            rate_limit_limit: Some(60),
            rate_limit_reset: None,
            revision: 0,
        };
        let pending = QuotaAttempt::for_headers(Some(&signals), "github.com", &Default::default());
        signals.notify_rate_limit_event(legacy.clone());
        assert!(signals.update_android_network(facts(1, AndroidProxy::Direct)));
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert("x-ratelimit-limit", "60".parse().unwrap());
        headers.insert("x-ratelimit-remaining", "39".parse().unwrap());
        pending.observe(pending.order(), 200, &headers);
        assert!(signals.quota_snapshot(|| None).unwrap().is_empty());
        // A legacy write can settle after a route switch.
        let queued = if cfg!(target_os = "android") {
            assert!(writes.try_recv().is_err());
            legacy
        } else {
            writes.try_recv().unwrap().event
        };
        signals.notify_rate_limit_event(queued.clone());
        assert_eq!(signals.quota_snapshot(|| None).unwrap().len(), 1);
        assert!(writes.try_recv().is_err());
        assert!(signals.update_android_network(facts(2, manual("proxy", 8080))));
        assert!(signals.quota_snapshot(|| None).unwrap().is_empty());
        let reopened = RuntimeSignals::with_hub(Arc::default());
        assert!(reopened.update_android_network(facts(3, AndroidProxy::Unavailable)));
        assert!(reopened
            .quota_snapshot(|| Some(vec![queued]))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn previous_network_or_account_cannot_publish_late_quota_observations() {
        let signals = RuntimeSignals::with_hub(Arc::new(EventHub::default()));
        signals.replace_oauth_session(None);
        let observe = |attempt: &QuotaAttempt, value: &'static str| {
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert("x-ratelimit-limit", "100".parse().unwrap());
            headers.insert("x-ratelimit-remaining", value.parse().unwrap());
            attempt.observe(attempt.order(), 200, &headers);
        };
        let request =
            || QuotaAttempt::for_headers(Some(&signals), "github.com", &Default::default());
        let rows = || signals.quota_snapshot(|| Some(vec![])).unwrap();
        signals.update_android_network(facts(1, AndroidProxy::Direct));
        let old = request();
        observe(&old, "40");
        assert_eq!(rows().len(), 1);
        signals.update_android_network(facts(2, manual("proxy", 8080)));
        assert!(rows().is_empty());
        let new = request();
        observe(&new, "80");
        observe(&old, "3");
        assert_eq!(rows()[0].rate_limit_remaining, Some(80));
        signals.replace_oauth_session(Some("fixture"));
        observe(&new, "1");
        assert!(rows().is_empty());
    }
}
