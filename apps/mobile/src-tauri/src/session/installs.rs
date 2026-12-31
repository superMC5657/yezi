//! Only the core supplies native session targets. No path, Intent or system
//! session identifier is accepted from the WebView.
use super::{Reply, Session};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{future::Future, time::Duration};
use yezi_core::services::{
    ActionTarget, ApkInstaller, InstallReport, InstallSnapshot, InstallTarget, PackageReport,
    StartInstall,
};

const UNKNOWN: &str = "unavailable";

#[derive(Deserialize, Serialize)]
struct InstallSupport {
    enabled: bool,
    global_install_permission: bool,
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    #[serde(flatten)]
    support: InstallSupport,
    #[serde(flatten)]
    data: InstallSnapshot,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Created {
    Session { session_id: i32 },
    Rejected { error: String },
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
        let seconds = if method == "stageInstall" { 180 } else { 5 };
        let value = tokio::time::timeout(Duration::from_secs(seconds), self.0.invoke(method, body))
            .await
            .ok()
            .flatten()
            .ok_or(UNKNOWN)?;
        serde_json::from_value(value).map_err(|_| UNKNOWN)
    }

    async fn support(&self) -> Reply<InstallSupport> {
        self.call("installEnabled", json!({})).await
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

    async fn check(
        self,
        core: &yezi_core::runtime::CoreRuntime,
        device: impl Future<Output = Option<yezi_core::services::AndroidDevice>>,
    ) -> Reply<()>
    where
        T: Clone,
    {
        let guard = Android(self.0.clone());
        core.check_apk_updates(
            async {
                if !guard.support().await?.enabled {
                    return Err(UNKNOWN);
                }
                device.await.ok_or("device_unknown")
            },
            self,
        )
        .await
    }

    async fn read(self, session: &Session) -> Reply<Snapshot> {
        let core = session.running().await?;
        let support = self.support().await?;
        // A browsing build must leave any previous installer receipts alone.
        let data = if support.enabled {
            core.apk_installs(self).await?
        } else {
            InstallSnapshot::default()
        };
        Ok(Snapshot { support, data })
    }
}

impl<T: Transport> ApkInstaller for Android<T> {
    async fn package(&self, name: &str) -> Reply<PackageReport> {
        self.call("queryPackage", json!({"packageName":name})).await
    }

    async fn launch(&self, target: ActionTarget, uninstall: bool) -> Reply<()> {
        #[derive(Deserialize)]
        struct Started {
            started: bool,
        }
        let cmd = if uninstall {
            "uninstallPackage"
        } else {
            "openPackage"
        };
        self.call::<Started>(cmd, target)
            .await?
            .started
            .then_some(())
            .ok_or(UNKNOWN)
    }

    async fn create(&self, target: InstallTarget) -> Reply<i32> {
        match self.call("createInstall", target).await? {
            Created::Session { session_id } if session_id >= 0 => Ok(session_id),
            Created::Rejected { error } => Err(InstallReport::rejection(&error)),
            _ => Err(UNKNOWN),
        }
    }

    async fn stage(&self, target: InstallTarget) -> Reply<()> {
        self.write_session("stageInstall", target, "staged").await
    }

    async fn commit(&self, target: InstallTarget) -> Reply<()> {
        self.write_session("commitInstall", target, "submitted")
            .await
    }

    async fn query(&self, target: InstallTarget) -> Reply<InstallReport> {
        self.call("queryInstall", target).await
    }

    async fn abandon(&self, target: InstallTarget) {
        let _ = self.call::<Value>("abandonInstall", target).await;
    }
}

impl<T: Transport> Android<T> {
    async fn write_session(
        &self,
        method: &'static str,
        target: InstallTarget,
        expected: &str,
    ) -> Reply<()> {
        #[derive(Deserialize)]
        struct Receipt {
            status: String,
        }
        let receipt: Receipt = self.call(method, target).await?;
        match receipt.status.as_str() {
            status if status == expected => Ok(()),
            reason => Err(InstallReport::rejection(reason)),
        }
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
    if !android.support().await?.enabled {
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
    let support = android.support().await?;
    if !support.enabled {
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
        support,
        data: result?,
    })
}

#[cfg(target_os = "android")]
async fn management(app: tauri::AppHandle) -> Reply<Android<tauri::AppHandle>> {
    let android = Android(app);
    android
        .support()
        .await?
        .enabled
        .then_some(android)
        .ok_or(UNKNOWN)
}

#[cfg(target_os = "android")]
#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn preview_apk_link(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    app_id: String,
) -> Reply<yezi_core::services::Managed> {
    session
        .running()
        .await?
        .preview_apk_link(app_id, &Android(app))
        .await
}

#[cfg(target_os = "android")]
#[tauri::command(rename_all = "camelCase")]
pub(crate) async fn preview_apk_install(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    attempt_id: String,
) -> Reply<yezi_core::services::InstallPreview> {
    session
        .running()
        .await?
        .preview_apk_install(attempt_id, &management(app).await?)
        .await
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn manage_apk(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
    envelope: tauri::ipc::Request<'_>,
    request: yezi_core::services::ManageApk,
) -> Reply<()> {
    super::downloads::validate_envelope(&envelope)?;
    session
        .running()
        .await?
        .manage_apk(request, &management(app.clone()).await?)
        .await?;
    super::downloads::notify(&app);
    Ok(())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub(crate) async fn check_apk_updates(
    app: tauri::AppHandle,
    session: tauri::State<'_, Session>,
) -> Reply<()> {
    let core = session.running().await?;
    let result = Android(app.clone())
        .check(&core, crate::device::device_info(app.clone()))
        .await;
    super::downloads::notify(&app);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::from_value;

    #[derive(Clone)]
    struct System;

    #[tokio::test]
    async fn a_slow_device_query_cannot_restart_a_superseded_check() {
        let dir = tempfile::tempdir().unwrap();
        let paths = (dir.path().to_owned(), dir.path().join("cache"));
        let session = Session::default();
        let core = session.open(move || Ok(paths), || {}).await.unwrap();
        let entered = tokio::sync::Notify::new();
        let old = Android(System).check(&core, async {
            entered.notify_one();
            std::future::pending().await
        });
        let next = async {
            entered.notified().await;
            Android(System).check(&core, async { None }).await
        };
        let (first, second) =
            tokio::time::timeout(Duration::from_secs(10), async { tokio::join!(old, next) })
                .await
                .unwrap();
        assert_eq!(first, Ok(()));
        assert_eq!(second, Err("device_unknown"));
        assert!(session.shutdown().await);
    }
    impl Transport for System {
        async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
            assert_eq!(args, json!({}));
            match method {
                "installEnabled" => Some(json!({"enabled":true,"global_install_permission":true})),
                "installPermission" => Some(json!({"allowed":false})),
                "stalled" => std::future::pending().await,
                _ => panic!("unexpected interaction {method}"),
            }
        }
    }

    #[tokio::test]
    async fn management_only_forwards_the_bound_package_and_fails_closed() {
        use yezi_core::services::ManageApk;
        struct Packages;
        impl Transport for Packages {
            async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
                match method {
                    "installEnabled" => {
                        Some(json!({"enabled":true,"global_install_permission":false}))
                    }
                    "queryPackage" => {
                        assert_eq!(args, json!({"packageName":"org.localsend.localsend_app"}));
                        Some(json!({"status":"visible","installed":{
                            "package_name":args["packageName"],"version_code":24,
                            "version_name":"1","signer_sha256":["a".repeat(64)]
                        }}))
                    }
                    "openPackage" | "uninstallPackage" => {
                        assert_eq!(
                            args,
                            json!({"packageName":"org.localsend.localsend_app","versionCode":"24","signerSha256":["a".repeat(64)]})
                        );
                        Some(json!({"started":method=="openPackage"}))
                    }
                    _ => panic!("unexpected interaction {method}"),
                }
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let paths = (dir.path().to_owned(), dir.path().join("cache"));
        let session = Session::default();
        session.open(move || Ok(paths), || {}).await.unwrap();
        let core = session.running().await.unwrap();
        let android = Android(Packages);
        let id = "localsend/localsend";
        let preview =
            serde_json::to_value(core.preview_apk_link(id.into(), &android).await.unwrap())
                .unwrap();
        let request = |action| json!({"appId":id,"id":preview["id"],"action":action});
        for key in [
            "packageName",
            "signerSha256",
            "versionCode",
            "intent",
            "app_id",
        ] {
            let mut forged = request("link");
            forged[key] = json!(true);
            assert!(from_value::<ManageApk>(forged).is_err());
        }
        for (action, expected) in [
            ("link", Ok(())),
            ("open", Ok(())),
            ("uninstall", Err(UNKNOWN)),
            ("unlink", Ok(())),
            ("open", Err("stale")),
        ] {
            assert_eq!(
                core.manage_apk(from_value(request(action)).unwrap(), &android)
                    .await,
                expected
            );
        }
        assert!(session.shutdown().await);
    }

    #[test]
    fn install_accepts_only_the_decision_and_attempt_keys() {
        let request = json!({
            "attemptId":"b".repeat(32), "installId":"a".repeat(32),
            "previousInstallId":null, "allowUnverified":false, "previewId":"b".repeat(32), "allowSourceChange":false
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
        assert_eq!(InstallReport::rejection("success"), UNKNOWN);
        assert_eq!(InstallReport::rejection("no_space"), "no_space");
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
                    "stageInstall" => {
                        assert_eq!(args["sessionId"], 42);
                        Some(json!({"status":"staged"}))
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
            expected: None,
            session_id: None,
        };
        target.session_id = Some(android.create(target.clone()).await.unwrap());
        android.stage(target.clone()).await.unwrap();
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
                "enabled":true, "global_install_permission":true, "revision":0, "installs":[], "installed":[]
            })
        );
        assert!(session.shutdown().await);
    }
}
