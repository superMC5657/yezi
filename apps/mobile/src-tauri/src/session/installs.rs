//! Only the core supplies native session targets. No path, Intent or system
//! session identifier is accepted from the WebView.
use super::{Reply, Session};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{future::Future, time::Duration};
use yezi_core::services::{
    ApkInstaller, InstallReport, InstallSnapshot, InstallTarget, StartInstall,
};

const UNKNOWN: &str = "unavailable";

#[derive(Serialize)]
pub(crate) struct Snapshot {
    enabled: bool,
    #[serde(flatten)]
    data: InstallSnapshot,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Created {
    Session { session_id: i32 },
    Rejected { error: String },
}

fn rejected(reason: &str) -> &'static str {
    match reason {
        "permission_required" => "permission_required",
        "no_space" => "no_space",
        "conflict" => "conflict",
        "denied" => "denied",
        "file_changed" => "file_changed",
        "failed" => "failed",
        _ => UNKNOWN,
    }
}

trait Transport: Send + Sync + 'static {
    fn invoke(
        &self,
        method: &'static str,
        args: Value,
    ) -> impl Future<Output = Option<Value>> + Send;
}

#[cfg(target_os = "android")]
impl Transport for tauri::AppHandle {
    async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
        crate::device::invoke(self, method, args).await
    }
}

struct Android<T>(T);

impl<T: Transport> Android<T> {
    async fn call<R: DeserializeOwned>(
        &self,
        method: &'static str,
        args: impl Serialize,
    ) -> Reply<R> {
        let body = serde_json::to_value(args).map_err(|_| UNKNOWN)?;
        // A missing commit reply does not tell us whether Android accepted
        // the session. Leave that distinction to the core's recovery path.
        let seconds = if method == "commitInstall" { 180 } else { 5 };
        let value = tokio::time::timeout(Duration::from_secs(seconds), self.0.invoke(method, body))
            .await
            .ok()
            .flatten()
            .ok_or(UNKNOWN)?;
        serde_json::from_value(value).map_err(|_| UNKNOWN)
    }

    async fn enabled(&self) -> Reply<bool> {
        #[derive(Deserialize)]
        struct Build {
            enabled: bool,
        }
        Ok(self
            .call::<Build>("installEnabled", json!({}))
            .await?
            .enabled)
    }

    async fn permission(&self) -> Reply<bool> {
        #[derive(Deserialize)]
        struct Permission {
            allowed: bool,
        }
        Ok(self
            .call::<Permission>("installPermission", json!({}))
            .await?
            .allowed)
    }

    async fn read(self, session: &Session) -> Reply<Snapshot> {
        let core = session.running().await?;
        let enabled = self.enabled().await?;
        // A browsing build must leave any previous installer receipts alone.
        let data = if enabled {
            core.apk_installs(self).await?
        } else {
            InstallSnapshot::default()
        };
        Ok(Snapshot { enabled, data })
    }
}

impl<T: Transport> ApkInstaller for Android<T> {
    async fn create(&self, target: InstallTarget) -> Reply<i32> {
        match self.call("createInstall", target).await? {
            Created::Session { session_id } if session_id >= 0 => Ok(session_id),
            Created::Rejected { error } => Err(rejected(&error)),
            _ => Err(UNKNOWN),
        }
    }

    async fn commit(&self, target: InstallTarget) -> Reply<()> {
        #[derive(Deserialize)]
        struct Receipt {
            status: String,
        }
        let receipt: Receipt = self.call("commitInstall", target).await?;
        match receipt.status.as_str() {
            "submitted" => Ok(()),
            reason => Err(rejected(reason)),
        }
    }

    async fn query(&self, target: InstallTarget) -> Reply<InstallReport> {
        self.call("queryInstall", target).await
    }

    async fn abandon(&self, target: InstallTarget) {
        let _ = self.call::<Value>("abandonInstall", target).await;
    }
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn apk_installs(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<Snapshot> {
    Android(app).read(&session).await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_settings(app: tauri::AppHandle) -> Reply<()> {
    let android = Android(app);
    if !android.enabled().await? {
        return Err(UNKNOWN);
    }
    android.call::<Value>("installSettings", json!({})).await?;
    Ok(())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_permission(app: tauri::AppHandle) -> Reply<bool> {
    Android(app).permission().await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn install_apk(
    app: tauri::AppHandle,
    envelope: tauri::ipc::Request<'_>,
    session: tauri::State<'_, Session>,
    request: StartInstall,
) -> Reply<Snapshot> {
    super::downloads::validate_envelope(&envelope)?;
    let core = session.running().await?;
    let android = Android(app.clone());
    if !android.enabled().await? {
        return Err(UNKNOWN);
    }
    if !android.permission().await? {
        return Err("permission_required");
    }
    let device = crate::device::device_info(app.clone())
        .await
        .ok_or("device_unknown")?;
    let result = core.start_apk_install(request, device, android).await;
    super::downloads::notify(&app);
    Ok(Snapshot {
        enabled: true,
        data: result?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;

    struct System;
    impl Transport for System {
        async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
            assert_eq!(args, json!({}));
            match method {
                "installEnabled" => Some(json!({"enabled":true})),
                "installPermission" => Some(json!({"allowed":false})),
                "stalled" => std::future::pending().await,
                _ => panic!("unexpected interaction {method}"),
            }
        }
    }

    #[test]
    fn install_accepts_only_the_decision_and_attempt_keys() {
        let request = json!({
            "attemptId":"b".repeat(32), "installId":"a".repeat(32),
            "previousInstallId":null, "allowUnverified":false
        });
        assert!(from_value::<StartInstall>(request.clone()).is_ok());
        for key in [
            "path",
            "packageName",
            "sessionId",
            "status",
            "sha256",
            "allow_unverified",
        ] {
            let mut inner = request.clone();
            inner[key] = json!(true);
            assert!(from_value::<StartInstall>(inner).is_err());
            assert!(!super::super::downloads::only_request(
                &json!({"request":request,(key):1})
            ));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn missing_or_ambiguous_receipts_never_imply_success() {
        assert!(from_value::<Created>(json!({"session_id":1,"error":"failed"})).is_err());
        assert_eq!(rejected("success"), UNKNOWN);
        assert_eq!(rejected("no_space"), "no_space");
        assert_eq!(
            Android(System).call::<Value>("stalled", json!({})).await,
            Err(UNKNOWN)
        );
        assert!(!Android(System).permission().await.unwrap());
    }

    #[tokio::test]
    async fn bridge_binds_native_arguments_and_never_turns_a_timeout_into_failure() {
        struct Installer;
        impl Transport for Installer {
            async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
                assert_eq!(args["attemptId"], "a".repeat(32));
                assert_eq!(args["packageName"], "org.yezi.fixture");
                assert_eq!(args["installId"], "b".repeat(32));
                match method {
                    "createInstall" => {
                        assert_eq!(args["sessionId"], Value::Null);
                        Some(json!({"session_id":42}))
                    }
                    "commitInstall" => {
                        assert_eq!(args["sessionId"], 42);
                        assert_eq!(args["sha256"], "c".repeat(64));
                        assert_eq!(args["size"], 2048);
                        None
                    }
                    "queryInstall" => Some(json!({
                        "attempt_id": args["attemptId"], "install_id": args["installId"],
                        "session_id": 42, "package_name": args["packageName"], "status":"pending"
                    })),
                    _ => panic!("unexpected interaction {method}"),
                }
            }
        }
        let android = Android(Installer);
        let mut target = InstallTarget {
            attempt_id: "a".repeat(32),
            install_id: "b".repeat(32),
            package_name: "org.yezi.fixture".into(),
            sha256: "c".repeat(64),
            size: 2048,
            session_id: None,
        };
        target.session_id = Some(android.create(target.clone()).await.unwrap());
        assert_eq!(android.commit(target.clone()).await, Err(UNKNOWN));
        android.query(target).await.unwrap();
    }

    #[tokio::test]
    async fn cold_snapshot_never_checks_permission_or_creates_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let paths = (dir.path().to_owned(), dir.path().join("cache"));
        let session = Session::default();
        assert!(Android(System).read(&session).await.is_err());
        session.open(move || Ok(paths), || {}).await.unwrap();
        let snapshot = Android(System).read(&session).await.unwrap();
        assert_eq!(
            serde_json::to_value(snapshot).unwrap(),
            json!({
                "enabled":true, "revision":0, "installs":[], "installed":[]
            })
        );
        assert!(session.shutdown().await);
    }
}
