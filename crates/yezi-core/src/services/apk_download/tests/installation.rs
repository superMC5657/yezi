use super::super::install::*;
use super::*;
use serde_json::{to_value, Value};
use tokio::sync::Notify;

async fn wait(gate: &Notify) {
    tokio::time::timeout(Duration::from_secs(10), gate.notified())
        .await
        .unwrap();
}

fn request(n: u32, previous: Option<u32>) -> StartInstall {
    StartInstall {
        attempt_id: format!("{:032x}", 1),
        install_id: format!("{n:032x}"),
        previous_install_id: previous.map(|v| format!("{v:032x}")),
        allow_unverified: false,
    }
}

async fn complete(rt: &CoreRuntime, check: ApkChecksum) -> PathBuf {
    let mut attempt = begin(rt, choose(rt, 1, &release(check)).await).unwrap();
    let bytes = vec![42; SIZE];
    let path = attempt.dir.join("complete.apk");
    fs::write(attempt.dir.join("candidate.apk"), &bytes).unwrap();
    attempt.task.received = SIZE as u64;
    attempt.task.sha256 = Some(yezi_model::sha256_digest_hex(&bytes));
    attempt.task.digest = if check == ApkChecksum::Available {
        Digest::Verified
    } else {
        Digest::CompletedUnverified
    };
    attempt.task.facts = Some(facts());
    attempt.finish(Ok(()));
    path
}

#[derive(Default)]
struct Bridge {
    state: Option<Arc<AppState>>,
    failure: Option<&'static str>,
    query: Option<Value>,
    gate: Option<Arc<(Notify, Notify)>>,
    commit_gate: Option<Arc<(Notify, Notify)>>,
    abandoned: Option<Arc<Notify>>,
}

fn bridge(rt: &CoreRuntime) -> Bridge {
    Bridge {
        state: Some(rt.state.clone()),
        ..Default::default()
    }
}

fn report(n: u32, status: &str) -> Value {
    let req = request(n, None);
    json!({
        "attempt_id":req.attempt_id, "install_id":req.install_id, "session_id":n,
        "package_name":PACKAGE, "status":status, "installed":facts()
    })
}

impl ApkInstaller for Bridge {
    async fn create(&self, target: InstallTarget) -> Result<i32> {
        assert!(self.state.is_some(), "unexpected session creation");
        assert!(target.session_id.is_none());
        assert_eq!(target.package_name, PACKAGE);
        if let Some((start, resume)) = self.gate.as_deref() {
            start.notify_one();
            wait(resume).await;
        }
        if self.failure == Some("create_timeout") {
            return Err("unavailable");
        }
        Ok(i32::from_str_radix(&target.install_id, 16).unwrap())
    }

    async fn commit(&self, target: InstallTarget) -> Result<()> {
        let state = self.state.as_ref().unwrap();
        let receipts = state.db().unwrap().apk_install_receipts().unwrap();
        let row: Value = serde_json::from_str(&receipts[0]).unwrap();
        assert_eq!(row["session_id"], target.session_id.unwrap());
        assert_eq!(row["item"]["install_id"], target.install_id);
        assert_eq!(row["item"]["attempt_id"], target.attempt_id);
        assert_eq!(row["item"]["status"], "preparing");
        if let Some((start, resume)) = self.commit_gate.as_deref() {
            start.notify_one();
            wait(resume).await;
        }
        assert_eq!(target.size, SIZE as u64);
        assert_eq!(
            target.sha256,
            yezi_model::sha256_digest_hex(&vec![42; SIZE])
        );
        let path = state
            .data_dir
            .join("apk-downloads")
            .join(target.attempt_id)
            .join("complete.apk");
        let written = fs::read(path).unwrap();
        if yezi_model::sha256_digest_hex(&written) != target.sha256 {
            return Err("file_changed");
        }
        self.failure.map_or(Ok(()), Err)
    }

    async fn query(&self, _: InstallTarget) -> Result<InstallReport> {
        if let Some((start, resume)) = self.gate.as_deref() {
            start.notify_one();
            wait(resume).await;
        }
        if let Some(reason) = self.failure {
            return Err(reason);
        }
        Ok(serde_json::from_value(self.query.clone().expect("unexpected query")).unwrap())
    }

    async fn abandon(&self, _: InstallTarget) {
        self.abandoned
            .as_ref()
            .expect("unexpected abandon")
            .notify_one();
    }
}

async fn observe(rt: &CoreRuntime, query: Value) -> Value {
    let snapshot = rt
        .apk_installs(Bridge {
            query: Some(query),
            ..Default::default()
        })
        .await
        .unwrap();
    to_value(snapshot).unwrap()
}

#[tokio::test]
async fn consent_is_separate_from_the_download_and_is_checked_for_every_retry() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let path = complete(&rt, ApkChecksum::Absent).await;
    let mut decision = request(2, None);
    assert_eq!(
        rt.start_apk_install(decision.clone(), device(), Bridge::default())
            .await
            .unwrap_err(),
        "unverified"
    );
    decision.allow_unverified = true;
    rt.start_apk_install(decision, device(), bridge(&rt))
        .await
        .unwrap();
    assert_eq!(
        observe(&rt, report(2, "cancelled")).await["installs"][0]["status"],
        "cancelled"
    );
    let mut retry = request(3, Some(2));
    assert_eq!(
        rt.start_apk_install(retry.clone(), device(), Bridge::default())
            .await
            .unwrap_err(),
        "unverified"
    );
    retry.allow_unverified = true;
    fs::write(&path, vec![41; SIZE]).unwrap();
    assert_eq!(
        rt.start_apk_install(retry, device(), Bridge::default())
            .await
            .unwrap_err(),
        "file_changed"
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn concurrent_start_cannot_replace_the_download_or_create_another_session() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let path = complete(&rt, ApkChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let system = Bridge {
        gate: Some(gate.clone()),
        ..bridge(&rt)
    };
    let start = rt.start_apk_install(request(2, None), device(), system);
    let race = async {
        wait(&gate.0).await;
        assert_eq!(
            observe(&rt, Value::Null).await["installs"][0]["status"],
            "preparing"
        );
        assert_eq!(
            rt.start_apk_install(request(3, None), device(), Bridge::default())
                .await
                .unwrap_err(),
            "already_started"
        );
        let retry = choose(&rt, 2, &release(ApkChecksum::Available)).await;
        assert_eq!(begin(&rt, retry).err(), Some("already_started"));
        fs::write(&path, vec![43; SIZE]).unwrap();
        gate.1.notify_one();
    };
    let (result, _) = tokio::join!(start, race);
    assert_eq!(
        to_value(result.unwrap()).unwrap()["installs"][0]["status"],
        "file_changed"
    );
    assert!(!path.exists());
    assert_eq!(wait_done(&rt).await.status, Status::Blocked);
}

#[tokio::test]
async fn lost_creation_reply_and_changed_release_abandon_before_commit() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    let abandoned = Arc::new(Notify::new());
    let system = Bridge {
        failure: Some("create_timeout"),
        abandoned: Some(abandoned.clone()),
        ..bridge(&rt)
    };
    rt.start_apk_install(request(2, None), device(), system)
        .await
        .unwrap();
    wait(&abandoned).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let system = Bridge {
        gate: Some(gate.clone()),
        abandoned: Some(abandoned.clone()),
        ..bridge(&rt)
    };
    let start = rt.start_apk_install(request(3, Some(2)), device(), system);
    let refresh = async {
        wait(&gate.0).await;
        let mut changed = release(ApkChecksum::Available);
        changed.release.as_mut().unwrap().id = Some("new".into());
        rt.state
            .db()
            .unwrap()
            .save_app_detail(APP, &changed)
            .unwrap();
        gate.1.notify_one();
    };
    assert_eq!(tokio::join!(start, refresh).0.unwrap_err(), STALE);
    wait(&abandoned).await;
    assert!(observe(&rt, Value::Null).await["installed"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn restart_and_late_callbacks_cannot_replay_or_misattribute_success() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    rt.start_apk_install(request(2, None), device(), bridge(&rt))
        .await
        .unwrap();
    let pending = observe(&rt, report(2, "pending")).await;
    assert_eq!(pending["installed"], json!([]));
    assert_eq!(pending["installs"][0]["status"], "pending");
    assert_eq!(pending["installs"][0]["app_name"], "LocalSend");
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    for field in ["session_id", "install_id", "attempt_id", "package_name"] {
        let mut wrong = report(2, "success");
        wrong[field] = if field == "session_id" {
            json!(99)
        } else {
            json!("wrong")
        };
        assert_eq!(
            observe(&rt, wrong).await["installs"][0]["status"],
            "pending"
        );
    }
    let gate = Arc::new((Notify::new(), Notify::new()));
    let delayed = rt.apk_installs(Bridge {
        gate: Some(gate.clone()),
        query: Some(report(2, "success")),
        ..Default::default()
    });
    let retry = async {
        wait(&gate.0).await;
        assert_eq!(
            observe(&rt, report(2, "cancelled")).await["installs"][0]["status"],
            "cancelled"
        );
        for req in [request(3, None), request(2, Some(2))] {
            assert_eq!(
                rt.start_apk_install(req, device(), Bridge::default())
                    .await
                    .unwrap_err(),
                "already_started"
            );
        }
        rt.start_apk_install(request(3, Some(2)), device(), bridge(&rt))
            .await
            .unwrap();
        gate.1.notify_one();
    };
    let latest = to_value(tokio::join!(delayed, retry).0.unwrap()).unwrap();
    assert_eq!(latest["installs"].as_array().unwrap().len(), 1);
    assert_eq!(
        latest["installs"][0]["install_id"],
        request(3, None).install_id
    );
    assert_eq!(latest["installed"], json!([]));
    let success = observe(&rt, report(3, "success")).await;
    assert_eq!(success["installed"][0]["version_code"], 25);
    assert_eq!(success["installed"][0]["version"], "v99");
    assert_eq!(success["installed"][0]["version_name"], "2.5.0");
    assert_eq!(observe(&rt, report(3, "failed")).await, success);
    assert_eq!(
        rt.start_apk_install(request(4, Some(3)), device(), Bridge::default())
            .await
            .unwrap_err(),
        "already_started"
    );
    let new_download = begin(&rt, choose(&rt, 2, &release(ApkChecksum::Absent)).await).unwrap();
    new_download.finish(Err("network_failed"));
    let after = observe(&rt, Value::Null).await;
    assert_eq!(after["installs"], json!([]));
    assert_eq!(after["installed"], success["installed"]);
}

#[tokio::test]
async fn lost_commit_visibility_and_unrelated_package_are_never_success() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    let system = Bridge {
        failure: Some("unavailable"),
        ..bridge(&rt)
    };
    let response = rt
        .start_apk_install(request(2, None), device(), system)
        .await
        .unwrap();
    assert_eq!(
        to_value(response).unwrap()["installs"][0]["status"],
        "unknown"
    );
    for (field, value) in [
        ("package_name", json!("unrelated")),
        ("version_name", json!("new")),
        ("version_code", json!(26)),
        ("signer_sha256", json!(["b".repeat(64)])),
        ("signer_sha256", json!([])),
    ] {
        let mut wrong = report(2, "success");
        wrong["installed"][field] = value;
        assert_eq!(observe(&rt, wrong).await["installed"], json!([]));
    }
    let mut restricted = report(2, "success");
    restricted["installed"] = Value::Null;
    assert_eq!(
        observe(&rt, restricted).await["installs"][0]["status"],
        "unknown"
    );
    assert_eq!(
        observe(&rt, report(2, "unknown")).await["installed"],
        json!([])
    );
    assert_eq!(
        rt.start_apk_install(request(3, Some(2)), device(), Bridge::default())
            .await
            .unwrap_err(),
        "already_started"
    );
    assert_eq!(
        observe(&rt, report(2, "success")).await["installs"][0]["status"],
        "installed"
    );
}

#[tokio::test]
async fn permission_write_and_system_failures_are_distinct_retryable_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    let mut previous = None;
    for (n, reason) in [
        (2, "permission_required"),
        (3, "failed"),
        (4, "no_space"),
        (5, "denied"),
        (6, "conflict"),
    ] {
        let system = Bridge {
            failure: (n <= 3).then_some(reason),
            ..bridge(&rt)
        };
        rt.start_apk_install(request(n, previous), device(), system)
            .await
            .unwrap();
        let snapshot = observe(&rt, report(n, reason)).await;
        assert_eq!(
            snapshot["installs"][0]["status"],
            if n == 2 { "denied" } else { reason }
        );
        assert_eq!(snapshot["installed"], json!([]));
        previous = Some(n);
    }
}

#[tokio::test]
async fn failed_binding_cannot_submit_and_unfinished_creation_recovers_without_replay() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let abandoned = Arc::new(Notify::new());
    let system = Bridge {
        gate: Some(gate.clone()),
        abandoned: Some(abandoned.clone()),
        ..bridge(&rt)
    };
    let start = rt.start_apk_install(request(2, None), device(), system);
    let block = async {
        wait(&gate.0).await;
        rt.state
            .db()
            .unwrap()
            .conn()
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        gate.1.notify_one();
    };
    assert_eq!(tokio::join!(start, block).0.unwrap_err(), STORAGE);
    wait(&abandoned).await;
    assert!(rt.shutdown().await);
    drop(rt);

    let rt = runtime(&dir);
    let recovered = rt
        .apk_installs(Bridge {
            abandoned: Some(abandoned.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    wait(&abandoned).await;
    let snapshot = to_value(recovered).unwrap();
    assert_eq!(snapshot["installs"][0]["status"], "failed");
    assert_eq!(snapshot["installed"], json!([]));
    assert_eq!(observe(&rt, Value::Null).await, snapshot);
    rt.start_apk_install(request(3, Some(2)), device(), bridge(&rt))
        .await
        .unwrap();
}

#[test]
fn long_version_codes_are_exact_in_both_directions() {
    let mut apk = facts();
    apk.version_code = 9_007_199_254_740_993;
    let encoded = to_value(&apk).unwrap();
    assert_eq!(encoded["version_code"], "9007199254740993");
    assert_eq!(serde_json::from_value::<ApkFacts>(encoded).unwrap(), apk);
    assert_eq!(InstallReport::rejection("cancelled"), "cancelled");
}

#[tokio::test]
async fn binding_does_not_report_submission_while_native_copy_is_running() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, ApkChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let system = Bridge {
        commit_gate: Some(gate.clone()),
        ..bridge(&rt)
    };
    let install = rt.start_apk_install(request(2, None), device(), system);
    let resume = async {
        wait(&gate.0).await;
        let during = observe(&rt, Value::Null).await;
        assert_eq!(during["installs"][0]["status"], "preparing");
        assert_eq!(during["installed"], json!([]));
        gate.1.notify_one();
    };
    let snapshot = to_value(tokio::join!(install, resume).0.unwrap()).unwrap();
    assert_eq!(snapshot["installs"][0]["status"], "submitted");
}
