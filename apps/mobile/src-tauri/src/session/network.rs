#[cfg(target_os = "android")]
use super::CoreRuntime;
use super::{HostQuotaEvent, Reply, Session};
use serde::Serialize;
use std::sync::Arc;
use yezi_core::services::{prepare_mirror_input, AndroidProxyStatus};

#[cfg(target_os = "android")]
type SessionState<'a> = tauri::State<'a, Session>;
#[cfg(not(target_os = "android"))]
type SessionState<'a> = &'a Session;

#[derive(Default)]
pub(super) struct Watch {
    pub(super) changed: Arc<tokio::sync::Notify>,
    #[cfg(target_os = "android")]
    attached: tokio::sync::OnceCell<()>,
}

#[cfg(target_os = "android")]
impl Watch {
    // Kotlin delivers the initial observation before acknowledging registration.
    // The same private channel remains active while the WebView is absent.
    pub(super) async fn attach(&self, app: tauri::AppHandle, core: &Arc<CoreRuntime>) {
        use tauri::{
            ipc::{Channel, InvokeResponseBody},
            Manager,
        };
        self.attached
            .get_or_init(|| async {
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
                let _ = tokio::time::timeout(
                    std::time::Duration::from_secs(3),
                    crate::device::invoke(&app, "networkStatus", serde_json::json!(channel)),
                )
                .await;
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
            })
            .await;
    }
}

#[derive(Serialize)]
pub(crate) struct NetworkSettings {
    active_mirror: String,
    generation: String,
    proxy: AndroidProxyStatus,
    quotas: Option<Vec<HostQuotaEvent>>,
}

#[cfg_attr(target_os = "android", tauri::command)]
pub(crate) async fn network_settings(session: SessionState<'_>) -> Reply<NetworkSettings> {
    let network = session.running().await?.network();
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
            proxy,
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
    use serde_json::json;
    use yezi_core::events::CoreEvent;
    use yezi_core::models::QuotaResource;

    #[tokio::test]
    async fn mirror_settings_survive_restart_without_leaking_or_modifying_the_system_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let paths = || {
            let path = dir.path().to_owned();
            move || Ok((path.clone(), path.join("cache")))
        };
        let session = Session::default();
        let core = session.open(paths(), || {}).await.unwrap();
        assert_eq!(
            network_settings(&session).await.unwrap().proxy,
            AndroidProxyStatus::Unavailable
        );
        let facts = json!({"sequence":1,"network":12,"proxy":{"kind":"manual","host":"local.example","port":8080,"exclusions":[]}});
        core.network()
            .update_android_network(serde_json::from_value(facts).unwrap());
        let before = network_settings(&session).await.unwrap();
        assert_eq!(before.active_mirror, "direct");
        assert_eq!(before.proxy, AndroidProxyStatus::System);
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
            session.1.changed.notified(),
        )
        .await
        .unwrap();
        core.events.emit(CoreEvent::OAuthExpired);
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            session.1.changed.notified(),
        )
        .await
        .unwrap();
        assert!(session.shutdown().await);
        drop(core);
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
