#[cfg(target_os = "android")]
use super::CoreRuntime;
use super::{HostQuotaEvent, Reply, SessionState};
use serde::Serialize;
use std::sync::Arc;
use yezi_core::services::{prepare_mirror_input, AndroidProxyStatus};

#[derive(Default)]
pub(super) struct Watch {
    pub(super) changed: Arc<tokio::sync::Notify>,
    observer: std::sync::OnceLock<()>,
    attached: tokio::sync::OnceCell<serde_json::Value>,
}

impl Watch {
    async fn ensure_attached(
        &self,
        observe: impl FnOnce(),
        register: impl std::future::Future<Output = Option<serde_json::Value>>,
    ) {
        // Quota and account changes still need delivery if Android registration fails.
        self.observer.get_or_init(observe);
        let _ = self
            .attached
            .get_or_try_init(|| async {
                tokio::time::timeout(std::time::Duration::from_secs(3), register)
                    .await
                    .ok()
                    .flatten()
                    .ok_or(())
            })
            .await;
    }

    // Kotlin delivers the initial observation before acknowledging registration.
    // The same private channel remains active while the WebView is absent.
    #[cfg(target_os = "android")]
    pub(super) async fn attach(&self, app: tauri::AppHandle, core: &Arc<CoreRuntime>) {
        use tauri::{
            ipc::{Channel, InvokeResponseBody},
            Manager,
        };
        self.ensure_attached(
            || {
                let app = app.clone();
                let changed = self.changed.clone();
                core.spawn_observer(async move {
                    loop {
                        changed.notified().await;
                        if let Some(view) = app.get_webview_window("main") {
                            let _ = view
                                .eval("window.dispatchEvent(new Event('yezi://network-changed'))");
                        }
                    }
                });
            },
            async {
                let weak = Arc::downgrade(core);
                let changed = self.changed.clone();
                let channel = Channel::<serde_json::Value>::new(move |message| {
                    if let (Some(core), InvokeResponseBody::Json(data)) = (weak.upgrade(), message)
                    {
                        if let Ok(facts) = serde_json::from_str(&data) {
                            if core.network().update_android_network(facts) {
                                changed.notify_one();
                            }
                        }
                    }
                    Ok(())
                });
                let channel = serde_json::json!(channel);
                crate::device::invoke(&app, "networkStatus", channel.clone()).await?;
                Some(channel)
            },
        )
        .await;
    }
}

#[derive(Serialize)]
pub(crate) struct NetworkSettings {
    active_mirror: String,
    generation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy: Option<AndroidProxyStatus>,
    quotas: Option<Vec<HostQuotaEvent>>,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn network_settings(
    #[cfg(target_os = "android")] app: tauri::AppHandle,
    #[cfg(target_os = "android")] recheck: Option<bool>,
    session: SessionState<'_>,
) -> Reply<NetworkSettings> {
    let core = session.running().await?;
    let system_proxy = session.platform().has_system_proxy();
    #[cfg(target_os = "android")]
    if system_proxy {
        // Reuse the private channel on an explicit retry. Ordinary reads and
        // change notifications only consume the most recent observation.
        if let (Some(true), Some(channel)) = (recheck, session.network.attached.get()) {
            tokio::time::timeout(
                std::time::Duration::from_secs(3),
                crate::device::invoke(&app, "networkStatus", channel.clone()),
            )
            .await
            .ok()
            .flatten()
            .ok_or("read_failed")?;
        } else {
            session.network.attach(app, &core).await;
        }
    }
    let network = core.network();
    tokio::task::spawn_blocking(move || {
        let (generation, proxy) = network.android_session();
        let active_mirror = network.active_mirror().map_err(|_| "read_failed")?;
        let quotas = network.list_host_quotas().ok();
        if generation != network.android_session().0 {
            return Err("session_changed");
        }
        Ok(NetworkSettings {
            active_mirror,
            generation,
            proxy: system_proxy.then_some(proxy),
            quotas,
        })
    })
    .await
    .map_err(|_| "read_failed")?
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn switch_mirror(session: SessionState<'_>, mirror_id: String) -> Reply<String> {
    let network = session.running().await?.network();
    let value = prepare_mirror_input(&mirror_id).map_err(|_| "invalid_mirror")?;
    tokio::task::spawn_blocking(move || match network.switch_mirror(&value) {
        Ok(true) => Ok(value),
        _ => Err("save_failed"),
    })
    .await
    .map_err(|_| "save_failed")?
}

#[derive(Serialize)]
pub(crate) struct Measurement {
    generation: String,
    success: bool,
    latency_ms: u32,
}

#[cfg_attr(target_os = "android", tauri::command(rename_all = "camelCase"))]
pub(crate) async fn test_proxy(session: SessionState<'_>, proxy_url: String) -> Reply<Measurement> {
    let network = session.running().await?.network();
    let generation = network.android_session().0;
    let value = prepare_mirror_input(&proxy_url).map_err(|_| "invalid_mirror")?;
    let test = network
        .test_proxy(Some(&value))
        .await
        .map_err(|_| "test_failed")?;
    if generation != network.android_session().0 {
        return Err("session_changed");
    }
    Ok(Measurement {
        generation,
        success: test.success,
        latency_ms: test.latency_ms,
    })
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::session::Session;
    use serde_json::json;
    use yezi_core::events::CoreEvent;
    use yezi_core::models::QuotaResource;

    #[tokio::test(start_paused = true)]
    async fn native_watch_retries_failures_and_timeouts_with_one_observer() {
        let watch = Watch::default();
        let observers = std::cell::Cell::new(0);
        let attempts = std::cell::Cell::new(0);
        let observe = || observers.set(observers.get() + 1);
        watch.ensure_attached(observe, async { None }).await;
        assert!(watch.attached.get().is_none());
        watch.ensure_attached(observe, std::future::pending()).await;
        assert!(watch.attached.get().is_none());
        let retry = || {
            watch.ensure_attached(observe, async {
                attempts.set(attempts.get() + 1);
                tokio::task::yield_now().await;
                Some(json!({}))
            })
        };
        tokio::join!(retry(), retry());
        retry().await;
        assert!(watch.attached.get().is_some());
        assert_eq!(attempts.get(), 1);
        assert_eq!(observers.get(), 1);
    }

    #[tokio::test]
    async fn mirror_settings_survive_restart_without_leaking_or_modifying_the_system_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let paths = || {
            let path = dir.path().to_owned();
            move || Ok((path.clone(), path.join("cache")))
        };
        let session = Session::default();
        let (changed, mut events) = tokio::sync::mpsc::unbounded_channel();
        let core = session
            .open_observed(paths(), move |event| changed.send(event).unwrap())
            .await
            .unwrap();
        assert_eq!(
            network_settings(&session).await.unwrap().proxy,
            Some(AndroidProxyStatus::Unavailable)
        );
        let facts = json!({"sequence":1,"network":12,"proxy":{"kind":"manual","host":"local.example","port":8080,"exclusions":[]}});
        core.network()
            .update_android_network(serde_json::from_value(facts).unwrap());
        let before = network_settings(&session).await.unwrap();
        assert_eq!(before.active_mirror, "direct");
        assert_eq!(before.proxy, Some(AndroidProxyStatus::System));
        assert_eq!(
            switch_mirror(&session, "mirror.example".into())
                .await
                .unwrap(),
            "https://mirror.example"
        );
        for invalid in [
            "http://bad.example",
            "https://127.0.0.1",
            "https://user:pass@bad.example",
        ] {
            assert_eq!(
                test_proxy(&session, invalid.into()).await.err(),
                Some("invalid_mirror")
            );
            assert_eq!(
                switch_mirror(&session, invalid.into()).await.unwrap_err(),
                "invalid_mirror"
            );
        }
        let current = network_settings(&session).await.unwrap();
        assert_eq!(before.generation, current.generation);
        let wire = serde_json::to_string(&current).unwrap();
        assert!(!wire.contains("pass") && !wire.contains("local.example"));
        assert_eq!(current.active_mirror, "https://mirror.example");
        let invalid = json!({"sequence":2,"network":12,"proxy":{"kind":"manual","host":"bad@proxy.example","port":8080,"exclusions":[]}});
        let route = core.network();
        assert!(route.update_android_network(serde_json::from_value(invalid).unwrap()));
        let failed = network_settings(&session).await.unwrap();
        assert_eq!(failed.proxy, Some(AndroidProxyStatus::Unavailable));
        assert_eq!(failed.active_mirror, current.active_mirror);
        assert!(!serde_json::to_string(&failed)
            .unwrap()
            .contains("proxy.example"));
        let direct = json!({"sequence":3,"network":12,"proxy":{"kind":"direct"}});
        assert!(route.update_android_network(serde_json::from_value(direct).unwrap()));
        let stale = json!({"sequence":2,"network":12,"proxy":{"kind":"unavailable"}});
        assert!(!route.update_android_network(serde_json::from_value(stale).unwrap()));
        let recovered = network_settings(&session).await.unwrap();
        assert_eq!(recovered.proxy, Some(AndroidProxyStatus::Direct));
        assert_eq!(recovered.active_mirror, current.active_mirror);
        drop(route);
        core.events.emit(CoreEvent::QuotaUpdated(HostQuotaEvent {
            host: "github.com".into(),
            resource: QuotaResource::Core,
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            revision: 1,
        }));
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            session.network.changed.notified(),
        )
        .await
        .unwrap();
        core.events.emit(CoreEvent::OAuthExpired);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            session.network.changed.notified(),
        )
        .await
        .unwrap();
        core.events.emit(CoreEvent::CatalogSynced);
        // A quota event must not create a second expiry notification.
        for expected in [super::super::Change::Account, super::super::Change::Catalog] {
            assert_eq!(
                tokio::time::timeout(std::time::Duration::from_secs(2), events.recv())
                    .await
                    .unwrap(),
                Some(expected)
            );
        }
        assert!(session.shutdown().await);
        drop(core);
        let generic = Session {
            platform: super::super::Platform::Ios,
            ..Session::default()
        };
        generic.open(paths(), || {}).await.unwrap();
        let restored = network_settings(&generic).await.unwrap();
        assert_eq!(restored.active_mirror, current.active_mirror);
        assert!(serde_json::to_value(restored)
            .unwrap()
            .get("proxy")
            .is_none());
        assert!(generic.network.attached.get().is_none());
        assert!(generic.shutdown().await);

        let reopened = Session::default();
        reopened.open(paths(), || {}).await.unwrap();
        assert_eq!(
            network_settings(&reopened).await.unwrap().active_mirror,
            current.active_mirror
        );
        assert_eq!(switch_mirror(&reopened, "".into()).await.unwrap(), "direct");
        assert!(reopened.shutdown().await);
    }
}
