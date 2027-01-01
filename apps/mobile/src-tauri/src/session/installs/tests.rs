use super::*;
use crate::session::{tests::sandbox, Platform};
use serde_json::{from_value, to_value};
use std::{collections::VecDeque, sync::Arc};

const PROJECT: &str = "localsend/localsend";

#[derive(Clone)]
struct Probe {
    support: Option<Value>,
    permissions: Arc<Mutex<VecDeque<Option<bool>>>>,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl Probe {
    fn new(support: Option<Value>, permissions: &[Option<bool>]) -> Self {
        Self {
            support,
            permissions: Arc::new(Mutex::new(permissions.iter().copied().collect())),
            calls: Default::default(),
        }
    }

    fn limited(permissions: &[Option<bool>]) -> Self {
        Self::new(
            Some(json!({"query":true,"install":"source","uninstall":false})),
            permissions,
        )
    }

    fn calls(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.calls.lock().unwrap())
    }
}

impl Transport for Probe {
    async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
        self.calls.lock().unwrap().push(method);
        match method {
            "installEnabled" => self.support.clone(),
            "installPermission" => self
                .permissions
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected authorization probe")
                .map(|allowed| json!({"allowed":allowed})),
            "installSettings" => Some(json!({})),
            "queryPackage" => Some(json!({"status":"visible","installed":{
                "package_name":args["packageName"],"version_code":24,
                "version_name":"1","signer_sha256":["a".repeat(64)]
            }})),
            _ => panic!("unexpected system operation {method}"),
        }
    }
}

async fn resume(session: &Session, dir: &tempfile::TempDir) {
    session.open(sandbox(dir.path()), || {}).await.unwrap();
}

async fn open(session: &Session) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    resume(session, &dir).await;
    dir
}

fn action(id: &Value, action: &str) -> ManageApk {
    from_value(json!({"appId":PROJECT,"id":id,"action":action})).unwrap()
}

async fn linked(session: &Session) -> Value {
    let android = Android(Probe::limited(&[]));
    let preview =
        serde_json::to_value(android.link(session, PROJECT.into()).await.unwrap()).unwrap();
    android
        .manage(session, action(&preview["id"], "link"))
        .await
        .unwrap();
    serde_json::to_value(android.read(session).await.unwrap()).unwrap()
}

// The core tests issue actual prompt IDs against completed downloads. Here we
// control ticket order independently of the package and permission responses.
fn confirmation(session: &Session) -> StartInstall {
    confirmation_with(
        session,
        InstallRequirements {
            unverified: false,
            source_changed: false,
        },
    )
}

fn confirmation_with(session: &Session, requirements: InstallRequirements) -> StartInstall {
    let consent = session.consent();
    let generation = consent.begin().unwrap();
    let attempt = "a".repeat(32);
    let id = format!("{generation:032x}");
    consent.current(generation).unwrap().ticket = Some(Ticket {
        requirements,
        attempt: attempt.clone(),
        id: id.clone(),
        binding: "verified-attempt".into(),
    });
    StartInstall {
        attempt_id: attempt,
        preview_id: id,
        install_id: "b".repeat(32),
        previous_install_id: None,
        allow_unverified: false,
        allow_source_change: false,
    }
}

async fn device() -> Option<AndroidDevice> {
    Some(AndroidDevice {
        system_version: "16".into(),
        abis: vec!["x86_64".into()],
    })
}

#[tokio::test]
async fn browser_and_missing_bridge_refuse_direct_commands_and_keep_confirmed_rows() {
    let session = Session::default();
    let dir = open(&session).await;
    let before = linked(&session).await;
    let id = &before["installed"][0]["id"];
    assert!(id.is_string());
    assert!(session.shutdown().await);
    for platform in [Platform::Android, Platform::Ios] {
        let session = Session {
            platform,
            ..Default::default()
        };
        resume(&session, &dir).await;
        let probe = Probe::new(
            Some(json!({"query":false,"install":"unsupported","uninstall":false})),
            &[],
        );
        let android = || Android(probe.clone());
        let read = android().read(&session).await;
        if platform.has_apk() {
            assert!(!read.unwrap().enabled);
        } else {
            assert!(read.is_err());
        }
        assert!(android().preview(&session, "a".repeat(32)).await.is_err());
        assert!(android().link(&session, PROJECT.into()).await.is_err());
        for name in ["link", "unlink", "uninstall", "open"] {
            assert!(android().manage(&session, action(id, name)).await.is_err());
        }
        assert!(android()
            .check(&session, async { panic!("device queried") })
            .await
            .is_err());
        assert!(android()
            .install(
                &session,
                confirmation(&session),
                async { panic!("device queried") },
                || panic!("published")
            )
            .await
            .is_err());
        assert!(android().settings(&session).await.is_err());
        assert!(android().on_return(&session).await.is_err());
        let calls = probe.calls();
        assert_eq!(calls.is_empty(), !platform.has_apk());
        assert!(calls.iter().all(|name| *name == "installEnabled"));
        assert!(session.shutdown().await);
    }
    let session = Session::default();
    resume(&session, &dir).await;
    let after = to_value(Android(Probe::limited(&[])).read(&session).await.unwrap()).unwrap();
    assert_eq!(after["installed"], before["installed"]);
    assert_eq!(after["installs"], before["installs"]);
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn independent_inventory_and_explicit_authorization_do_not_require_uninstall() {
    let session = Session::default();
    let _dir = open(&session).await;
    let probe = Probe::limited(&[Some(false), Some(true)]);
    let android = || Android(probe.clone());
    let failed = session
        .startup(Android(Probe::new(None, &[])).support())
        .await
        .unwrap();
    assert_eq!(to_value(failed.capabilities).unwrap()["install"], "failed");
    assert!(Android(Probe::new(None, &[])).read(&session).await.is_err());
    let facts = to_value(
        session
            .startup(android().support())
            .await
            .unwrap()
            .capabilities,
    )
    .unwrap();
    assert_eq!(facts["install"], "source");
    assert_eq!(facts["query"], true);
    assert_eq!(facts["uninstall"], false);
    assert_eq!(probe.calls(), ["installEnabled"]);
    let snapshot = serde_json::to_value(android().read(&session).await.unwrap()).unwrap();
    assert_eq!(snapshot["installed"], json!([]));
    assert_eq!(probe.calls(), ["installEnabled"]);
    let before = linked(&session).await;
    assert_eq!(
        android()
            .manage(&session, action(&before["installed"][0]["id"], "uninstall"))
            .await,
        Err(UNKNOWN)
    );
    assert_eq!(android().on_return(&session).await, Err(UNKNOWN));
    assert_eq!(android().settings(&session).await, Err(UNKNOWN));
    assert_eq!(probe.calls(), ["installEnabled"; 2]);
    let request = confirmation(&session);
    assert_eq!(
        android()
            .install(
                &session,
                request.clone(),
                async { panic!("device queried before permission") },
                || panic!("published")
            )
            .await
            .err(),
        Some("permission_required")
    );
    assert_eq!(probe.calls(), ["installEnabled", "installPermission"]);
    android().settings(&session).await.unwrap();
    assert_eq!(android().settings(&session).await, Err(UNKNOWN));
    assert_eq!(android().on_return(&session).await, Ok(true));
    assert_eq!(android().on_return(&session).await, Err(UNKNOWN));
    assert_eq!(
        probe.calls(),
        [
            "installEnabled",
            "installSettings",
            "installEnabled",
            "installEnabled",
            "installPermission"
        ]
    );
    assert_eq!(
        android()
            .install(&session, request, device(), || panic!("published"))
            .await
            .err(),
        Some("stale")
    );
    assert_eq!(
        serde_json::to_value(android().read(&session).await.unwrap()).unwrap(),
        before
    );
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn missing_risk_decisions_consume_the_ticket_before_any_authorization_read() {
    let session = Session::default();
    let _dir = open(&session).await;
    let android = Android(Probe::limited(&[]));
    for (unverified, reason) in [(true, "unverified"), (false, "source_changed")] {
        let mut request = confirmation_with(
            &session,
            InstallRequirements {
                unverified,
                source_changed: !unverified,
            },
        );
        assert_eq!(
            android
                .authorize(&session, &mut request, device())
                .await
                .err(),
            Some(reason)
        );
        assert_eq!(
            android
                .authorize(&session, &mut request, device())
                .await
                .err(),
            Some("stale")
        );
        assert!(android.0.calls().is_empty());
        assert_eq!(android.settings(&session).await, Err(UNKNOWN));
        assert_eq!(android.0.calls(), ["installEnabled"]);
    }
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn settings_return_is_bound_to_a_successful_trip_and_the_current_prompt() {
    struct SettingsProbe {
        opened: bool,
        started: tokio::sync::Notify,
        resume: tokio::sync::Notify,
    }

    impl Transport for SettingsProbe {
        async fn invoke(&self, method: &'static str, _: Value) -> Option<Value> {
            match method {
                "installEnabled" => {
                    Some(json!({"query":true,"install":"global","uninstall":false}))
                }
                "installSettings" => self.opened.then(|| json!({})),
                "installPermission" => {
                    self.started.notify_one();
                    self.resume.notified().await;
                    Some(json!({"allowed":true}))
                }
                _ => panic!("unexpected {method}"),
            }
        }
    }

    let session = Session::default();
    let _dir = open(&session).await;
    let android = |opened| {
        Android(SettingsProbe {
            opened,
            started: Default::default(),
            resume: Default::default(),
        })
    };
    let deny = || async {
        let mut request = confirmation(&session);
        let probe = Android(Probe::limited(&[Some(false)]));
        assert_eq!(
            probe
                .authorize(&session, &mut request, device())
                .await
                .err(),
            Some("permission_required")
        );
    };
    deny().await;
    assert_eq!(android(false).settings(&session).await, Err(UNKNOWN));
    let reader = Android(Probe::limited(&[Some(false), None]));
    assert_eq!(reader.on_return(&session).await, Err(UNKNOWN));
    let slow = android(true);
    for supersede in [false, true] {
        deny().await;
        slow.settings(&session).await.unwrap();
        let (old, ()) = tokio::join!(slow.on_return(&session), async {
            slow.0.started.notified().await;
            if supersede {
                confirmation(&session);
            } else {
                assert_eq!(reader.on_return(&session).await, Ok(false));
            }
            slow.0.resume.notify_one();
        });
        assert_eq!(old, Err("stale"));
        assert_eq!(reader.on_return(&session).await, Err(UNKNOWN));
    }
    deny().await;
    slow.settings(&session).await.unwrap();
    assert_eq!(
        reader.on_return(&session).await,
        Err("permission_unavailable")
    );
    assert_eq!(reader.on_return(&session).await, Err(UNKNOWN));
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn revocation_or_failed_recheck_consumes_consent_without_handoff() {
    let session = Session::default();
    let _dir = open(&session).await;
    let before = linked(&session).await;
    for (recheck, error) in [
        (Some(false), "permission_required"),
        (None, "permission_unavailable"),
    ] {
        let probe = Probe::limited(&[Some(true), recheck, Some(true), Some(true)]);
        let android = || Android(probe.clone());
        let request = confirmation(&session);
        assert_eq!(
            android()
                .install(&session, request.clone(), device(), || panic!("published"))
                .await
                .err(),
            Some(error)
        );
        assert_eq!(
            probe.calls(),
            ["installEnabled", "installPermission", "installPermission"]
        );
        let mut fresh = confirmation(&session);
        assert_eq!(
            android()
                .install(&session, request, device(), || panic!("published"))
                .await
                .err(),
            Some("stale")
        );
        assert!(probe.calls().is_empty());
        android()
            .authorize(&session, &mut fresh, device())
            .await
            .unwrap();
        assert_eq!(fresh.preview_id, "verified-attempt");
        assert_eq!(
            probe.calls(),
            ["installEnabled", "installPermission", "installPermission"]
        );
        assert_eq!(
            serde_json::to_value(android().read(&session).await.unwrap()).unwrap(),
            before
        );
    }
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn a_late_support_probe_cannot_replace_the_current_link_or_inventory() {
    use tokio::sync::Notify;
    #[derive(Clone, Default)]
    struct Delayed(Arc<Notify>, Arc<Notify>);
    impl Transport for Delayed {
        async fn invoke(&self, method: &'static str, _: Value) -> Option<Value> {
            assert_eq!(method, "installEnabled");
            self.0.notify_one();
            self.1.notified().await;
            Some(json!({"query":true,"install":"source","uninstall":false}))
        }
    }
    let session = Session::default();
    let _dir = open(&session).await;
    let slow = Delayed::default();
    let current = Android(Probe::limited(&[]));
    let delayed = Android(slow.clone());
    let (old, latest) = tokio::join!(delayed.link(&session, PROJECT.into()), async {
        slow.0.notified().await;
        let latest = current.link(&session, PROJECT.into()).await.unwrap();
        slow.1.notify_one();
        serde_json::to_value(latest).unwrap()
    });
    assert_eq!(old.unwrap_err(), "stale");
    current
        .manage(&session, action(&latest["id"], "link"))
        .await
        .unwrap();
    let (old, latest) = tokio::join!(Android(slow.clone()).read(&session), async {
        slow.0.notified().await;
        let latest = current.read(&session).await.unwrap();
        slow.1.notify_one();
        serde_json::to_value(latest).unwrap()
    });
    assert_eq!(old.err(), Some("stale"));
    assert_eq!(latest["installed"].as_array().unwrap().len(), 1);
    assert!(session.shutdown().await);
}

#[tokio::test]
async fn late_permission_cannot_open_settings_for_a_new_prompt() {
    let session = Session::default();
    let _dir = open(&session).await;
    let old = confirmation(&session);
    let probe = Probe::limited(&[Some(true), Some(false), Some(true), Some(true)]);
    let mut current = None;
    let delayed = async {
        current = Some(confirmation(&session));
        device().await
    };
    assert_eq!(
        Android(probe.clone())
            .install(&session, old, delayed, || panic!("published"))
            .await
            .err(),
        Some("stale")
    );
    assert_eq!(
        Android(probe.clone()).settings(&session).await,
        Err(UNKNOWN)
    );
    Android(probe)
        .authorize(&session, &mut current.unwrap(), device())
        .await
        .unwrap();
    assert!(session.shutdown().await);
}

#[derive(Clone)]
struct System;

#[tokio::test]
async fn a_slow_device_query_cannot_restart_a_superseded_check() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::default();
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let entered = tokio::sync::Notify::new();
    let old = Android(System).check(&session, async {
        entered.notify_one();
        std::future::pending().await
    });
    let next = async {
        entered.notified().await;
        Android(System).check(&session, async { None }).await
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
            "installEnabled" => Some(json!({"query":true,"install":"global","uninstall":true})),
            "installPermission" => Some(json!({"allowed":false})),
            "stalled" => std::future::pending().await,
            _ => panic!("unexpected interaction {method}"),
        }
    }
}

#[tokio::test]
async fn management_only_forwards_the_bound_package_and_fails_closed() {
    struct Packages;
    impl Transport for Packages {
        async fn invoke(&self, method: &'static str, args: Value) -> Option<Value> {
            match method {
                "installEnabled" => Some(json!({"query":true,"install":"source","uninstall":true})),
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
    let session = Session::default();
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let android = Android(Packages);
    let id = "localsend/localsend";
    let preview = serde_json::to_value(android.link(&session, id.into()).await.unwrap()).unwrap();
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
            android
                .manage(&session, from_value(request(action)).unwrap())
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
    let session = Session::default();
    assert!(Android(System).read(&session).await.is_err());
    session.open(sandbox(dir.path()), || {}).await.unwrap();
    let snapshot = Android(System).read(&session).await.unwrap();
    assert_eq!(
        serde_json::to_value(snapshot).unwrap(),
        json!({
            "enabled":true, "global_install_permission":true, "revision":0, "installs":[], "installed":[]
        })
    );
    assert!(session.shutdown().await);
}
