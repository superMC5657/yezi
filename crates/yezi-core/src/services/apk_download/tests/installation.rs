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
        allow_source_change: false,
        preview_id: format!("{:032x}", 1),
    }
}

async fn complete(rt: &CoreRuntime, check: AssetChecksum) -> PathBuf {
    let mut attempt = begin(rt, choose(rt, 1, &release(check)).await).unwrap();
    let bytes = vec![42; SIZE];
    let path = attempt.dir.join("complete.apk");
    fs::write(attempt.dir.join("candidate.apk"), &bytes).unwrap();
    attempt.task.received = SIZE as u64;
    attempt.task.sha256 = Some(yezi_model::sha256_digest_hex(&bytes));
    attempt.task.digest = if check == AssetChecksum::Available {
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
    package: Option<Value>,
    package_gate: Option<Arc<(Notify, Notify)>>,
    action: Option<bool>,
    failure: Option<&'static str>,
    query: Option<Value>,
    gate: Option<Arc<(Notify, Notify)>>,
    stage_gate: Option<Arc<(Notify, Notify)>>,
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
    async fn package(&self, name: &str) -> Result<inventory::PackageReport> {
        assert_eq!(name, PACKAGE);
        if let Some((start, resume)) = self.package_gate.as_deref() {
            start.notify_one();
            wait(resume).await;
        }
        let default = if self.state.is_some() {
            json!({"status":"absent"})
        } else {
            json!({"status":"visible","installed":facts()})
        };
        Ok(serde_json::from_value(self.package.clone().unwrap_or(default)).unwrap())
    }

    async fn launch(&self, target: inventory::ActionTarget, uninstall: bool) -> Result<()> {
        assert_eq!(self.action, Some(uninstall));
        assert_eq!(
            to_value(target).unwrap(),
            json!({"packageName":PACKAGE,"versionCode":"24","signerSha256":["a".repeat(64)]})
        );
        Ok(())
    }

    async fn create(&self, target: InstallTarget) -> Result<i32> {
        assert!(self.state.is_some(), "unexpected session creation");
        assert!(target.session_id.is_none());
        if let Some(package) = &self.package {
            assert_eq!(
                target.expected.as_ref().unwrap().version_code,
                package["installed"]["version_code"].to_string()
            );
        } else {
            assert!(target.expected.is_none());
        }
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

    async fn stage(&self, target: InstallTarget) -> Result<()> {
        let state = self.state.as_ref().unwrap();
        let receipts = state.db().unwrap().apk_install_receipts().unwrap();
        let row: Value = serde_json::from_str(&receipts[0]).unwrap();
        assert_eq!(row["session_id"], target.session_id.unwrap());
        assert_eq!(row["item"]["install_id"], target.install_id);
        assert_eq!(row["item"]["attempt_id"], target.attempt_id);
        assert_eq!(row["item"]["status"], "preparing");
        if let Some((start, resume)) = self.stage_gate.as_deref() {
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
        Ok(())
    }

    async fn commit(&self, _: InstallTarget) -> Result<()> {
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
async fn prompts_are_distinct_and_only_the_private_binding_matches_the_verified_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    let mut decision = request(2, None);
    let system = Bridge {
        package: Some(json!({"status":"absent"})),
        ..Bridge::default()
    };
    let prompt = || rt.apk_install_prompt(decision.attempt_id.clone(), &system);
    let (first, binding) = prompt().await.unwrap();
    let (second, same) = prompt().await.unwrap();
    assert_ne!(first.id, second.id);
    assert_eq!(binding, same);
    assert_eq!(decision.preview_id, binding);
    assert!(!to_value(&first).unwrap().to_string().contains(&binding));
    decision.preview_id = first.id;
    assert!(rt
        .start_apk_install(decision.clone(), device(), system)
        .await
        .is_err());
    decision.preview_id = binding;
    rt.start_apk_install(decision, device(), bridge(&rt))
        .await
        .unwrap();
}

#[tokio::test]
async fn consent_is_separate_from_the_download_and_is_checked_for_every_retry() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let path = complete(&rt, AssetChecksum::Absent).await;
    let mut decision = request(2, None);
    let (prompt, _) = rt
        .apk_install_prompt(decision.attempt_id.clone(), &bridge(&rt))
        .await
        .unwrap();
    assert_eq!(prompt.requirements.check(&decision), Err("unverified"));
    assert_eq!(
        rt.start_apk_install(decision.clone(), device(), Bridge::default())
            .await
            .unwrap_err(),
        "unverified"
    );
    decision.allow_unverified = true;
    assert_eq!(prompt.requirements.check(&decision), Ok(()));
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
    let path = complete(&rt, AssetChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let abandoned = Arc::new(Notify::new());
    let system = Bridge {
        gate: Some(gate.clone()),
        abandoned: Some(abandoned.clone()),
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
        let retry = choose(&rt, 2, &release(AssetChecksum::Available)).await;
        assert_eq!(begin(&rt, retry).err(), Some("already_started"));
        fs::write(&path, vec![43; SIZE]).unwrap();
        gate.1.notify_one();
    };
    let (result, _) = tokio::join!(start, race);
    wait(&abandoned).await;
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
    complete(&rt, AssetChecksum::Available).await;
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
        let mut changed = release(AssetChecksum::Available);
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
    complete(&rt, AssetChecksum::Available).await;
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
    let new_download = begin(&rt, choose(&rt, 2, &release(AssetChecksum::Absent)).await).unwrap();
    new_download.finish(Err("network_failed"));
    let after = observe(&rt, Value::Null).await;
    assert_eq!(after["installs"], json!([]));
    assert_eq!(after["installed"], success["installed"]);
}

#[tokio::test]
async fn lost_commit_visibility_and_unrelated_package_are_never_success() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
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
    complete(&rt, AssetChecksum::Available).await;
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
    complete(&rt, AssetChecksum::Available).await;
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
    complete(&rt, AssetChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let system = Bridge {
        stage_gate: Some(gate.clone()),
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

fn visible(code: u64) -> Bridge {
    let mut installed = facts();
    installed.version_code = code;
    Bridge {
        package: Some(json!({"status":"visible","installed":installed})),
        ..Default::default()
    }
}

fn action(id: &str, name: &str) -> inventory::ManageApk {
    serde_json::from_value(json!({"appId":APP,"action":name,"id":id})).unwrap()
}

async fn link(rt: &CoreRuntime) -> inventory::Managed {
    let preview = rt.preview_apk_link(APP.into(), &visible(24)).await.unwrap();
    assert!(inventory::managed(&rt.state).unwrap().is_empty());
    rt.manage_apk(action(&preview.id, "link"), &visible(24))
        .await
        .unwrap();
    preview
}

#[tokio::test]
async fn link_is_explicit_revalidated_and_cannot_be_replayed_after_unlink() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    rt.state.db().unwrap().toggle_favorite(APP, true).unwrap();
    let first = rt
        .preview_apk_link(APP.to_uppercase(), &visible(24))
        .await
        .unwrap();
    assert_eq!(
        rt.manage_apk(action(&first.id, "link"), &visible(25)).await,
        Err("stale")
    );
    let linked = link(&rt).await;
    assert_eq!(linked.origin, inventory::Origin::Manual);
    assert!(linked.version.is_empty());
    assert_eq!(
        rt.preview_apk_link(APP.into(), &visible(24))
            .await
            .unwrap_err(),
        "conflict"
    );
    for (name, uninstall) in [("open", false), ("uninstall", true)] {
        let system = Bridge {
            action: Some(uninstall),
            ..visible(24)
        };
        rt.manage_apk(action(&linked.id, name), &system)
            .await
            .unwrap();
        assert_eq!(inventory::managed(&rt.state).unwrap()[0].version_code, 24);
    }
    rt.manage_apk(action(&linked.id, "unlink"), &Bridge::default())
        .await
        .unwrap();
    assert_eq!(
        rt.manage_apk(action(&linked.id, "link"), &visible(24))
            .await,
        Err("stale")
    );
    assert_eq!(
        rt.manage_apk(action(&linked.id, "uninstall"), &visible(24))
            .await,
        Err("stale")
    );
    assert_eq!(rt.state.db().unwrap().get_favorites().unwrap(), [APP]);
    assert!(inventory::managed(&rt.state).unwrap().is_empty());
}

#[tokio::test]
async fn restricted_and_late_observations_preserve_evidence_until_confirmed_removed() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    link(&rt).await;
    let missing = |status| Bridge {
        package: Some(json!({"status":status})),
        ..Default::default()
    };
    let restricted = to_value(rt.apk_installs(missing("unknown")).await.unwrap()).unwrap();
    let row = &restricted["installed"][0];
    assert_eq!(row["visibility"], "restricted");
    assert_eq!(row["version_code"], 24);
    assert_eq!(row["signer_sha256"], json!(facts().signer_sha256));
    let gate = Arc::new((Notify::new(), Notify::new()));
    let delayed = rt.apk_installs(Bridge {
        package_gate: Some(gate.clone()),
        ..missing("absent")
    });
    let newer = async {
        wait(&gate.0).await;
        rt.apk_installs(visible(26)).await.unwrap();
        gate.1.notify_one();
    };
    let result = to_value(tokio::join!(delayed, newer).0.unwrap()).unwrap();
    assert_eq!(result["installed"][0]["visibility"], "confirmed");
    assert_eq!(result["installed"][0]["version_code"], 26);
    let mut impostor = visible(27);
    impostor.package.as_mut().unwrap()["installed"]["signer_sha256"] = json!(["b".repeat(64)]);
    rt.apk_installs(impostor).await.unwrap();
    let conflict = inventory::managed(&rt.state).unwrap().remove(0);
    assert_eq!(conflict.visibility, inventory::Visibility::Conflict);
    assert_eq!(conflict.version_code, 26);
    rt.apk_installs(missing("absent")).await.unwrap();
    assert_eq!(
        inventory::managed(&rt.state).unwrap()[0].visibility,
        inventory::Visibility::Removed
    );
}

#[tokio::test]
async fn updates_require_a_verified_link_matching_signers_and_a_higher_code() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    let attempt = request(2, None).attempt_id;
    let preview = |system| {
        let id = attempt.clone();
        let rt = &rt;
        async move { rt.preview_apk_install(id, &system).await }
    };
    assert_eq!(preview(visible(24)).await.unwrap_err(), "unlinked");
    let mut linked = link(&rt).await;
    for (code, error) in [(25, "same_version"), (26, "downgrade")] {
        rt.apk_installs(visible(code)).await.unwrap();
        assert_eq!(preview(visible(code)).await.unwrap_err(), error);
    }
    for signers in [vec![], vec!["b".repeat(64)], vec!["a".repeat(64); 2]] {
        let mut other = visible(24);
        other.package.as_mut().unwrap()["installed"]["signer_sha256"] = json!(signers);
        assert_eq!(preview(other).await.unwrap_err(), "signature");
    }
    linked.release_repo = "previous/repo".into();
    inventory::save(&rt.state, &linked).unwrap();
    let before = preview(visible(24)).await.unwrap();
    assert!(before.requirements.source_changed);
    let mut req = request(2, None);
    assert_eq!(before.requirements.check(&req), Err("source_changed"));
    req.preview_id = before.id;
    let upgrade = || Bridge {
        state: Some(rt.state.clone()),
        ..visible(24)
    };
    assert_eq!(
        rt.start_apk_install(req.clone(), device(), upgrade())
            .await
            .unwrap_err(),
        "source_changed"
    );
    req.allow_source_change = true;
    assert_eq!(
        rt.start_apk_install(req.clone(), device(), visible(26))
            .await
            .unwrap_err(),
        "stale"
    );
    rt.start_apk_install(req.clone(), device(), upgrade())
        .await
        .unwrap();
    let cancelled = observe(&rt, report(2, "cancelled")).await;
    assert_eq!(cancelled["installed"][0]["version_code"], 24);
    req.previous_install_id = Some(req.install_id);
    req.install_id = format!("{:032x}", 3);
    rt.start_apk_install(req, device(), upgrade())
        .await
        .unwrap();
    let done = observe(&rt, report(3, "success")).await;
    assert_eq!(done["installed"].as_array().unwrap().len(), 1);
    let row = &done["installed"][0];
    assert_eq!(row["version_code"], 25);
    assert_eq!(row["version_name"], "2.5.0");
    assert_eq!(row["release_repo"], APP);
    assert_eq!(row["release_id"], "241");
    assert_eq!(row["origin"], "yezi");
    assert_eq!(observe(&rt, report(2, "cancelled")).await, done);
    // Old successful receipts migrate once, even if the user then opts out.
    rt.state
        .db()
        .unwrap()
        .exec_write("DELETE FROM apk_inventory", [])
        .unwrap();
    let migrated = inventory::managed(&rt.state).unwrap().remove(0);
    rt.manage_apk(action(&migrated.id, "unlink"), &Bridge::default())
        .await
        .unwrap();
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    assert!(inventory::managed(&rt.state).unwrap().is_empty());
}

#[tokio::test]
async fn a_late_package_preview_cannot_replace_the_new_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let gate = Arc::new((Notify::new(), Notify::new()));
    let old = Bridge {
        package_gate: Some(gate.clone()),
        ..visible(23)
    };
    let (first, latest) = tokio::join!(rt.preview_apk_link(APP.into(), &old), async {
        wait(&gate.0).await;
        let current = rt.preview_apk_link(APP.into(), &visible(24)).await.unwrap();
        gate.1.notify_one();
        current
    });
    assert_eq!(first.unwrap_err(), "stale");
    rt.manage_apk(action(&latest.id, "link"), &visible(24))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_successful_receipt_allows_a_new_download_only_after_removal_or_rollback() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    rt.start_apk_install(request(2, None), device(), bridge(&rt))
        .await
        .unwrap();
    let data = observe(&rt, report(2, "success")).await;
    assert_ne!(data["installs"][0]["can_redownload"], true);
    for (system, expected) in [
        (
            Bridge {
                package: Some(json!({"status":"unknown"})),
                ..Default::default()
            },
            false,
        ),
        (visible(26), false),
        (
            Bridge {
                package: Some(json!({"status":"absent"})),
                ..Default::default()
            },
            true,
        ),
        (visible(24), true),
    ] {
        let data = to_value(rt.apk_installs(system).await.unwrap()).unwrap();
        assert_eq!(data["installs"][0]["status"], "installed");
        assert_eq!(data["installs"][0]["can_redownload"] == true, expected);
    }
    let again = choose(&rt, 3, &release(AssetChecksum::Available)).await;
    assert_eq!(again.previous_attempt_id, Some(request(2, None).attempt_id));
    begin(&rt, again).unwrap().finish(Err("network_failed"));
    assert_eq!(inventory::managed(&rt.state).unwrap()[0].version_code, 24);
}

#[tokio::test]
async fn unknown_upgrade_does_not_mask_external_removal_or_claim_success() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    link(&rt).await;
    let mut req = request(2, None);
    req.preview_id = rt
        .preview_apk_install(req.attempt_id.clone(), &visible(24))
        .await
        .unwrap()
        .id;
    rt.start_apk_install(
        req,
        device(),
        Bridge {
            state: Some(rt.state.clone()),
            ..visible(24)
        },
    )
    .await
    .unwrap();
    for (system, visibility, code) in [
        (
            Bridge {
                package: Some(json!({"status":"absent"})),
                ..Default::default()
            },
            "removed",
            24,
        ),
        (visible(26), "confirmed", 26),
        (visible(25), "restricted", 26),
    ] {
        let mut success = report(2, "success");
        success["installed"] = Value::Null;
        let data = to_value(
            rt.apk_installs(Bridge {
                query: Some(success),
                ..system
            })
            .await
            .unwrap(),
        )
        .unwrap();
        assert_eq!(data["installs"][0]["status"], "unknown");
        assert_eq!(data["installed"][0]["visibility"], visibility);
        assert_eq!(data["installed"][0]["version_code"], code);
    }
}

#[tokio::test]
async fn release_changed_during_copy_abandons_the_written_session() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let abandoned = Arc::new(Notify::new());
    let system = Bridge {
        stage_gate: Some(gate.clone()),
        abandoned: Some(abandoned.clone()),
        ..bridge(&rt)
    };
    let start = rt.start_apk_install(request(2, None), device(), system);
    let refresh = async {
        wait(&gate.0).await;
        let mut changed = release(AssetChecksum::Available);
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
}

#[tokio::test]
async fn unlinked_after_removal_keeps_a_fresh_download_path_without_reusing_consent() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    rt.start_apk_install(request(2, None), device(), bridge(&rt))
        .await
        .unwrap();
    observe(&rt, report(2, "success")).await;
    let removed = to_value(rt.apk_installs(bridge(&rt)).await.unwrap()).unwrap();
    let row = &removed["installed"][0];
    assert_eq!(row["visibility"], "removed");
    rt.manage_apk(
        action(row["id"].as_str().unwrap(), "unlink"),
        &Bridge::default(),
    )
    .await
    .unwrap();
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    let data = to_value(rt.apk_installs(bridge(&rt)).await.unwrap()).unwrap();
    assert_eq!(data["installed"], json!([]));
    assert_eq!(data["installs"][0]["can_redownload"], true);
    assert_eq!(
        rt.start_apk_install(request(3, Some(2)), device(), bridge(&rt))
            .await
            .unwrap_err(),
        "already_started"
    );
    let again = choose(&rt, 4, &release(AssetChecksum::Available)).await;
    begin(&rt, again).unwrap().finish(Err("network_failed"));
    assert!(inventory::managed(&rt.state).unwrap().is_empty());
}

#[tokio::test]
async fn a_late_success_cannot_replace_a_newer_external_version_while_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    complete(&rt, AssetChecksum::Available).await;
    link(&rt).await;
    let mut req = request(2, None);
    req.preview_id = rt
        .preview_apk_install(req.attempt_id.clone(), &visible(24))
        .await
        .unwrap()
        .id;
    rt.start_apk_install(
        req,
        device(),
        Bridge {
            state: Some(rt.state.clone()),
            ..visible(24)
        },
    )
    .await
    .unwrap();
    observe(&rt, report(2, "unknown")).await;
    let gate = Arc::new((Notify::new(), Notify::new()));
    let old = rt.apk_installs(Bridge {
        gate: Some(gate.clone()),
        query: Some(report(2, "success")),
        ..visible(25)
    });
    let newer = async {
        wait(&gate.0).await;
        let latest = rt
            .apk_installs(Bridge {
                query: Some(report(2, "unknown")),
                ..visible(26)
            })
            .await
            .unwrap();
        gate.1.notify_one();
        to_value(latest).unwrap()
    };
    let (late, latest) = tokio::join!(old, newer);
    assert_eq!(latest["installed"][0]["version_code"], 26);
    assert_eq!(latest["installs"][0]["status"], "unknown");
    assert_eq!(to_value(late.unwrap()).unwrap(), latest);
}

#[tokio::test]
async fn a_filtered_miss_after_removal_is_restricted_until_a_new_observation() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    link(&rt).await;
    for (system, expected) in [
        (bridge(&rt), "removed"),
        (
            Bridge {
                package: Some(json!({"status":"unknown"})),
                ..Default::default()
            },
            "restricted",
        ),
        (visible(24), "confirmed"),
    ] {
        let snapshot = to_value(rt.apk_installs(system).await.unwrap()).unwrap();
        let row = &snapshot["installed"][0];
        assert_eq!(row["visibility"], expected);
        assert_eq!(row["version_code"], 24);
    }
}
