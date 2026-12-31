use super::*;
use crate::{models::AppDetail, runtime::BootstrapOptions, services::BrowseMode};
use serde_json::json;
use std::time::Duration;
use tempfile::TempDir;

mod installation;

const APP: &str = "localsend/localsend";
const NAME: &str = "LocalSend-universal.apk";
const PACKAGE: &str = "org.localsend.localsend_app";
const SIZE: usize = 4 * 1024 * 1024;

fn device() -> AndroidDevice {
    AndroidDevice {
        system_version: "16".into(),
        abis: vec!["x86_64".into()],
    }
}

fn facts() -> ApkFacts {
    ApkFacts {
        package_name: PACKAGE.into(),
        version_code: 25,
        version_name: Some("2.5.0".into()),
        signer_sha256: vec!["a".repeat(64)],
        min_sdk: 24,
        split: false,
        native_abis: vec![],
        device_sdk: 36,
        device_abis: device().abis,
        system_version: "16".into(),
    }
}

fn runtime(dir: &TempDir) -> Arc<CoreRuntime> {
    CoreRuntime::bootstrap(BootstrapOptions::isolated(dir.path())).unwrap()
}

fn release(check: ApkChecksum) -> AppDetail {
    let sha =
        (check == ApkChecksum::Available).then(|| yezi_model::sha256_digest_hex(&vec![42; SIZE]));
    serde_json::from_value(json!({
        "id": APP, "name":"LocalSend", "owner":"localsend", "repo":"localsend",
        "release":{"repo":APP,"id":"241","status":"available","asset_count":1,
            "asset_ids":{(NAME):"12"}, "apk_checksums":{(NAME):check}},
        "icon":"", "icon_bg":"", "description":"fixture", "stars":0, "forks":0, "license":"",
        "latest_version":"v99", "category":"network", "category_name":"network", "is_verified":false,
        "platforms":["android"], "changelog":"", "readme_markdown":"", "cached_at":crate::now_secs(),
        "releases":[{"name":NAME,"upstream_id":"12","size_bytes":SIZE,"os":"android","arch":"arm64","kind":"apk",
            "download_url": format!("https://github.com/{APP}/releases/download/v99/{NAME}"),"sha256":sha}]
    })).unwrap()
}

async fn choose(rt: &CoreRuntime, n: u32, detail: &AppDetail) -> StartApk {
    rt.state.db().unwrap().save_app_detail(APP, detail).unwrap();
    let choices = rt
        .detail()
        .browse_android_detail(APP, BrowseMode::Cached, Some(device()))
        .await
        .unwrap()
        .apk
        .unwrap();
    assert_eq!(choices.package_name.as_deref(), Some(PACKAGE));
    StartApk {
        app_id: APP.to_uppercase(),
        selection_key: choices.recommended.unwrap(),
        attempt_id: format!("{n:032x}"),
        previous_attempt_id: rt
            .apk_downloads()
            .await
            .unwrap()
            .tasks
            .into_iter()
            .find(|task| task.app_id == APP)
            .map(|task| task.attempt_id),
    }
}

fn begin(rt: &CoreRuntime, req: StartApk) -> Result<Attempt> {
    Registry::access(&rt.state, |r| {
        r.begin(&rt.state, req, device()).map(|v| v.0)
    })
}

async fn wait_done(rt: &CoreRuntime) -> Task {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let row = rt.apk_downloads().await.unwrap().tasks.remove(0);
            if !row.active() {
                return row;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn private_attempts_reject_unbound_expired_moved_and_unproven_selections() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let mut detail = release(ApkChecksum::Absent);
    let request = choose(&rt, 1, &detail).await;
    for id in [
        "https://example.invalid",
        "../candidate.apk",
        "abc",
        &"X".repeat(32),
    ] {
        let mut forged = request.clone();
        forged.attempt_id = id.into();
        assert!(begin(&rt, forged).is_err());
    }
    let mut forged = request.clone();
    forged.app_id = format!("https://github.com/{APP}");
    assert_eq!(begin(&rt, forged).err(), Some(STALE));
    let mut forged = request.clone();
    forged.selection_key = "a".repeat(64);
    assert!(begin(&rt, forged).is_err());
    rt.state
        .db()
        .unwrap()
        .exec_write("UPDATE app_details SET cached_at=0 WHERE app_id=?1", [APP])
        .unwrap();
    assert!(begin(&rt, request.clone()).is_err());
    detail.release.as_mut().unwrap().apk_checksums = None;
    let legacy = choose(&rt, 2, &detail).await;
    assert_eq!(begin(&rt, legacy).err(), Some(UNAVAILABLE));
    let mut detail = release(ApkChecksum::Absent);
    detail.releases[0].download_url = "https://example.invalid/tool.apk".into();
    rt.state
        .db()
        .unwrap()
        .save_app_detail(APP, &detail)
        .unwrap();
    assert!(begin(&rt, request.clone()).is_err());
    detail.release.as_mut().unwrap().repo = "another/repo".into();
    detail.releases[0].download_url =
        format!("https://github.com/another/repo/releases/download/v99/{NAME}");
    rt.state
        .db()
        .unwrap()
        .save_app_detail(APP, &detail)
        .unwrap();
    assert!(begin(&rt, request).is_err());
    assert!(rt.apk_downloads().await.unwrap().tasks.is_empty());
}

#[tokio::test]
async fn conflict_and_unavailable_never_reach_archive_reader_or_create_files() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    for (n, evidence, expected) in [
        (1, ApkChecksum::Conflict, Digest::Conflict),
        (2, ApkChecksum::Unavailable, Digest::Unavailable),
    ] {
        let req = choose(&rt, n, &release(evidence)).await;
        rt.start_apk_download(
            req,
            device(),
            |_| async { panic!("inspector called") },
            || {},
        )
        .await
        .unwrap();
        let task = wait_done(&rt).await;
        assert_eq!(task.status, Status::Blocked);
        assert_eq!(task.digest, expected);
        assert!(task.sha256.is_none());
        assert!(!dir
            .path()
            .join("apk-downloads")
            .join(task.attempt_id)
            .exists());
    }
}

#[tokio::test]
async fn cancel_retry_terminal_fence_and_private_write_failures() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let detail = release(ApkChecksum::Absent);
    let req = choose(&rt, 1, &detail).await;
    let first = begin(&rt, req.clone()).unwrap();
    let id = first.task.attempt_id.clone();
    fs::write(first.dir.join("transfer.part"), b"first").unwrap();
    assert_eq!(begin(&rt, req.clone()).err(), Some("already_started"));
    let cancel = rt.cancel_apk_download(id.clone()).await.unwrap();
    assert_eq!(cancel.tasks[0].status, Status::Cancelled);
    assert!(!first.dir.exists());
    assert_eq!(begin(&rt, req).err(), Some("already_started"));
    let second = begin(&rt, choose(&rt, 2, &detail).await).unwrap();
    let path = second.dir.join("transfer.part");
    fs::write(&path, b"second").unwrap();
    assert!(!Registry::progress(&rt.state, &id, 99, 100));
    first.finish(Err("cancelled"));
    rt.cancel_apk_download(id).await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"second");
    let fresh = rt.apk_downloads().await.unwrap();
    assert!(fresh.revision > cancel.revision);
    assert_eq!(fresh.tasks[0].received, 0);
    assert!(fresh.tasks[0].active());
    let mut second = second;
    let reason = second
        .task
        .transfer_error(PrivateError::Storage(io::ErrorKind::StorageFull.into()));
    second.finish(Err(reason));
    let failed = wait_done(&rt).await;
    assert_eq!(failed.reason.as_deref(), Some("no_space"));
    assert!(!path.exists());
    assert!(!Registry::progress(&rt.state, &failed.attempt_id, 88, 88));
    let third = begin(&rt, choose(&rt, 3, &detail).await).unwrap();
    let path = third.dir.join("candidate.apk");
    fs::write(&path, b"candidate").unwrap();
    rt.state
        .db()
        .unwrap()
        .conn()
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    third.finish(Ok(()));
    assert_eq!(wait_done(&rt).await.reason.as_deref(), Some(STORAGE));
    assert!(!path.parent().unwrap().exists());
}

#[tokio::test]
async fn mismatch_survives_late_cancel_but_cannot_replace_a_retry() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let detail = release(ApkChecksum::Available);
    for n in [1, 2] {
        let mut attempt = begin(&rt, choose(&rt, n, &detail).await).unwrap();
        let reason = attempt.task.transfer_error(PrivateError::Mismatch {
            expected: "a".repeat(64),
            actual: "b".repeat(64),
        });
        rt.cancel_apk_download(attempt.task.attempt_id.clone())
            .await
            .unwrap();
        if n == 1 {
            attempt.finish(Err(reason));
            let task = wait_done(&rt).await;
            assert_eq!(task.digest, Digest::Mismatch);
            assert_eq!(task.status, Status::Blocked);
            assert_eq!(task.sha256, Some("b".repeat(64)));
        } else {
            let retry = begin(&rt, choose(&rt, 3, &detail).await).unwrap();
            attempt.finish(Err(reason));
            let task = rt.apk_downloads().await.unwrap().tasks.remove(0);
            assert_eq!(task.attempt_id, retry.task.attempt_id);
            assert!(task.active());
            assert!(retry.dir.exists());
        }
    }
}

#[tokio::test]
async fn late_start_cannot_replace_a_newer_terminal_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let detail = release(ApkChecksum::Available);
    let late = choose(&rt, 1, &detail).await;
    let current = begin(&rt, choose(&rt, 2, &detail).await).unwrap();
    let id = current.task.attempt_id.clone();
    current.finish(Err("network_failed"));
    assert!(begin(&rt, late).is_err());
    assert_eq!(wait_done(&rt).await.attempt_id, id);
}

#[tokio::test]
async fn restart_discards_uncommitted_files_and_never_replays_an_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let req = choose(&rt, 1, &release(ApkChecksum::Absent)).await;
    let attempt = begin(&rt, req.clone()).unwrap();
    let path = attempt.dir.clone();
    let task = attempt.task.clone();
    drop(attempt);
    fs::create_dir(&path).unwrap();
    for name in ["transfer.part", "candidate.apk", "complete.apk"] {
        fs::write(path.join(name), b"partial").unwrap();
    }
    rt.state
        .db()
        .unwrap()
        .save_apk_attempt(&task.attempt_id, &serde_json::to_string(&task).unwrap())
        .unwrap();
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    let recovery = rt.apk_downloads().await.unwrap();
    assert_eq!(recovery.tasks[0].status, Status::Interrupted);
    assert!(!path.exists());
    assert_eq!(begin(&rt, req).err(), Some("already_started"));
}

#[tokio::test]
#[ignore = "apps/mobile/tests/https_download.py supplies an isolated mirror and CA"]
async fn private_https_transfer_and_inspection() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let host = "mirror.fixture.invalid";
    let port: u16 = std::env::var("YEZI_FIXTURE_TLS_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let ca = fs::read(std::env::var_os("YEZI_FIXTURE_TLS_CA").unwrap()).unwrap();
    assert!(rt
        .state
        .mirror
        .lock()
        .unwrap()
        .set_active_mirror(&format!("https://{host}:{port}")));
    rt.state
        .scope(async {
            let client = reqwest::Client::builder()
                .no_proxy()
                .https_only(true)
                .resolve(host, ([127, 0, 0, 1], port).into())
                .add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap())
                .build()
                .unwrap();
            yezi_net::client_registry::current().install_secure_download_fixture(
                &yezi_net::proxy::current_proxy_snapshot(),
                &[host.to_string()],
                client,
            );
        })
        .await;
    let (send_late, late) = tokio::sync::oneshot::channel();
    let mut delayed = Some(late);
    for (n, check, status) in [
        (1, ApkChecksum::Available, Status::Blocked),
        (2, ApkChecksum::Available, Status::Blocked),
        (3, ApkChecksum::Absent, Status::CompletedUnverified),
        (4, ApkChecksum::Available, Status::Blocked),
        (5, ApkChecksum::Available, Status::Blocked),
        (6, ApkChecksum::Available, Status::Verified),
    ] {
        if n == 6 {
            // Hold a real downloaded candidate in the native reader. A cancelled
            // bridge call may still try to deliver its result after the retry.
            let req = choose(&rt, 60, &release(check)).await;
            let id = req.attempt_id.clone();
            let (started, ready) = tokio::sync::oneshot::channel();
            let pending = delayed.take().unwrap();
            rt.start_apk_download(
                req,
                device(),
                move |_| async move {
                    started.send(()).unwrap();
                    pending.await.ok()
                },
                || {},
            )
            .await
            .unwrap();
            tokio::time::timeout(Duration::from_secs(10), ready)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                rt.apk_downloads().await.unwrap().tasks[0].status,
                Status::Inspecting
            );
            let cancelled = rt.cancel_apk_download(id.clone()).await.unwrap();
            assert_eq!(cancelled.tasks[0].status, Status::Cancelled);
            assert!(!dir.path().join("apk-downloads").join(id).exists());
        }
        let req = choose(&rt, n, &release(check)).await;
        let path = dir.path().join("apk-downloads").join(&req.attempt_id);
        let read = path.clone();
        let state = rt.state.clone();
        rt.start_apk_download(
            req.clone(),
            device(),
            move |id| async move {
                assert_ne!(n, 1);
                assert!(read.ends_with(id));
                assert_eq!(
                    fs::metadata(read.join("candidate.apk")).unwrap().len(),
                    SIZE as u64
                );
                let mut facts = facts();
                if n == 2 {
                    facts.package_name = "org.example.other".into();
                }
                if n == 4 {
                    fs::write(read.join("candidate.apk"), vec![43; SIZE]).unwrap();
                }
                if n == 5 {
                    let mut replaced = release(check);
                    replaced.release.as_mut().unwrap().id = Some("999".into());
                    state.db().unwrap().save_app_detail(APP, &replaced).unwrap();
                }
                Some(facts)
            },
            || {},
        )
        .await
        .unwrap();
        let row = wait_done(&rt).await;
        assert_eq!(row.status, status, "{row:?}");
        if n == 1 {
            assert_eq!(row.digest, Digest::Mismatch);
        }
        if n == 2 {
            assert_eq!(row.digest, Digest::Verified);
            assert_eq!(row.reason.as_deref(), Some("package_mismatch"));
        }
        if n == 4 {
            assert_eq!(row.reason.as_deref(), Some("file_changed"));
        }
        if n == 5 {
            assert_eq!(row.reason.as_deref(), Some(STALE));
        }
        assert_eq!(path.join("complete.apk").is_file(), row.complete());
        assert!(!path.join("candidate.apk").exists());
        assert!(!path.join("transfer.part").exists());
        if row.complete() {
            rt.recheck_apk(req.attempt_id, device()).await.unwrap();
        }
    }
    assert!(send_late.send(facts()).is_err());
    assert_eq!(wait_done(&rt).await.attempt_id, format!("{:032x}", 6));
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    let task = wait_done(&rt).await;
    assert_eq!(task.status, Status::Verified);
    let id = task.attempt_id;
    let mut replaced = release(ApkChecksum::Available);
    replaced.release.as_mut().unwrap().id = Some("999".into());
    rt.state
        .db()
        .unwrap()
        .save_app_detail(APP, &replaced)
        .unwrap();
    assert_eq!(
        rt.recheck_apk(id.clone(), device()).await.unwrap_err(),
        STALE
    );
    let path = dir
        .path()
        .join("apk-downloads")
        .join(&id)
        .join("complete.apk");
    fs::write(&path, vec![43; SIZE]).unwrap();
    assert_eq!(
        rt.recheck_apk(id, device()).await.unwrap_err(),
        "file_changed"
    );
    assert!(!path.exists());
}
