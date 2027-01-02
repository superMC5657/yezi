use super::*;
use crate::{models::AppDetail, runtime::BootstrapOptions, services::BrowseMode};
use serde_json::json;
use tempfile::TempDir;

const APP: &str = "acme/tool";
const NAME: &str = "Tool-Setup.exe";
const BODY: &[u8] = b"installer bytes";

fn sha(bytes: &[u8]) -> String {
    yezi_model::sha256_digest_hex(bytes)
}

fn runtime(dir: &TempDir) -> Arc<CoreRuntime> {
    CoreRuntime::bootstrap(BootstrapOptions::isolated(dir.path())).unwrap()
}

/// 存入一份详情和对应的原始发布响应。`id` 是构建资产编号，重传后会变化。
fn publish(rt: &CoreRuntime, id: u64) {
    publish_from(rt, id, APP, false);
}

fn publish_from(rt: &CoreRuntime, id: u64, repo: &str, private: bool) {
    let asset = json!({"id":id, "name":NAME, "size":BODY.len(),
        "browser_download_url":format!("https://github.com/{repo}/releases/download/v9/{NAME}")});
    let detail: AppDetail = serde_json::from_value(json!({
        "id":APP, "name":"Tool", "owner":"acme", "repo":"tool",
        "release":{"repo":repo,"id":"7","status":"available","asset_count":1,
            "asset_ids":{(NAME):id.to_string()}, "apk_checksums":{}},
        "icon":"", "icon_bg":"", "description":"", "stars":0, "forks":0, "license":"",
        "latest_version":"v9", "category":"dev", "category_name":"dev", "is_verified":false,
        "platforms":["windows"], "changelog":"", "readme_markdown":"", "cached_at":crate::now_secs(),
        "releases":[], "is_private":private
    }))
    .unwrap();
    let (owner, name) = repo.split_once('/').unwrap();
    let db = rt.state.db().unwrap();
    db.save_app_detail(APP, &detail).unwrap();
    db.save_etag(
        &crate::github::github_latest_release_endpoint(owner, name),
        "\"fixture\"",
        &json!({"id":7,"tag_name":"v9","assets":[asset]}).to_string(),
        crate::now_secs(),
    )
    .unwrap();
}

async fn request(rt: &CoreRuntime, n: u32) -> StartExport {
    let files = rt
        .detail()
        .browse_detail(APP, BrowseMode::Cached)
        .await
        .unwrap()
        .files
        .unwrap();
    assert!(!files.incomplete);
    let key = files.files[0].key.clone().unwrap();
    let previous = rt.file_exports().await.unwrap().tasks;
    StartExport {
        app_id: APP.into(),
        previous_attempt_id: previous
            .into_iter()
            .find(|t| t.file_key == key)
            .map(|t| t.attempt_id),
        file_key: key,
        attempt_id: format!("{n:032x}"),
    }
}

fn begin(rt: &CoreRuntime, req: StartExport) -> Result<(Attempt, Source)> {
    Registry::access(&rt.state, |r| {
        r.begin(&rt.state, req).map(|(a, _, source, _)| (a, source))
    })
}

type Basis = (Option<String>, AssetChecksum);
const UNPROVEN: Basis = (None, AssetChecksum::Absent);

async fn transfer(
    asset: ReleaseAsset,
    path: PathBuf,
    _: watch::Receiver<bool>,
) -> std::result::Result<(u64, String), PrivateError> {
    let actual = sha(BODY);
    if let Some(expected) = asset.sha256.filter(|sha| *sha != actual) {
        return Err(PrivateError::Mismatch { expected, actual });
    }
    fs::write(path, BODY).unwrap();
    Ok((BODY.len() as u64, actual))
}

async fn download(rt: &CoreRuntime, n: u32, basis: Basis) -> Task {
    let (mut attempt, source) = begin(rt, request(rt, n).await).unwrap();
    let result = attempt
        .run(source, std::future::ready(basis), transfer)
        .await;
    attempt.finish(result);
    only(rt).await
}

async fn only(rt: &CoreRuntime) -> Task {
    let mut tasks = rt.file_exports().await.unwrap().tasks;
    assert_eq!(tasks.len(), 1);
    tasks.remove(0)
}

fn private(rt: &CoreRuntime, task: &Task) -> PathBuf {
    root(&rt.state).join(&task.attempt_id)
}

async fn save_with(rt: &CoreRuntime, id: &str, receipt: Option<SaveReceipt>) -> Task {
    let result = rt
        .save_file_export(id.into(), move |_| std::future::ready(receipt), || {})
        .await;
    assert!(result.is_ok(), "{result:?}");
    only(rt).await
}

fn saved(bytes: &[u8]) -> Option<SaveReceipt> {
    Some(SaveReceipt::Saved {
        bytes: bytes.len() as u64,
        sha256: sha(bytes),
    })
}

#[tokio::test]
async fn saving_survives_cancel_and_unwritable_targets_and_only_trusts_written_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let task = download(&rt, 1, (Some(sha(BODY)), AssetChecksum::Available)).await;
    assert_eq!(
        (task.status, task.digest),
        (Status::Ready, Digest::Verified)
    );
    assert_eq!(task.sha256, Some(sha(BODY)));
    let id = task.attempt_id.clone();
    for (receipt, reason) in [
        (Some(SaveReceipt::Cancelled), None),
        (Some(SaveReceipt::Unwritable), Some("target_unwritable")),
        (Some(SaveReceipt::NoSpace), Some("target_no_space")),
        (Some(SaveReceipt::Unavailable), Some("picker_unavailable")),
        (None, Some("save_interrupted")),
        (saved(b"short"), Some("save_incomplete")),
    ] {
        let row = save_with(&rt, &id, receipt).await;
        assert_eq!((row.status, row.reason), (Status::Ready, reason));
        assert!(private(&rt, &row).join(READY).is_file());
    }
    let row = save_with(&rt, &id, saved(BODY)).await;
    assert_eq!((row.status, row.reason), (Status::Saved, None));
    assert!(!private(&rt, &row).exists());
    // 导出不留下 APK 回执或已装记录。
    assert!(rt
        .state
        .db()
        .unwrap()
        .current_apk_attempts()
        .unwrap()
        .is_empty());
    assert!(rt
        .state
        .db()
        .unwrap()
        .get_installed_apps()
        .unwrap()
        .is_empty());
    assert!(rt
        .save_file_export(id, |_| async { panic!("saved twice") }, || {})
        .await
        .is_err());
}

#[tokio::test]
async fn unproven_files_stay_unverified_and_contradicted_ones_are_never_offered() {
    for (basis, status, digest, reason) in [
        (UNPROVEN, Status::Ready, Digest::Unverified, None),
        (
            (Some("a".repeat(64)), AssetChecksum::Available),
            Status::Blocked,
            Digest::Mismatch,
            Some("digest_mismatch"),
        ),
        (
            (None, AssetChecksum::Conflict),
            Status::Blocked,
            Digest::Conflict,
            Some("digest_conflict"),
        ),
        (
            (None, AssetChecksum::Unavailable),
            Status::Blocked,
            Digest::Unavailable,
            Some("digest_unavailable"),
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(&dir);
        publish(&rt, 12);
        let task = download(&rt, 1, basis).await;
        assert_eq!(
            (task.status, task.digest, task.reason),
            (status, digest, reason)
        );
        assert_eq!(private(&rt, &task).exists(), status == Status::Ready);
        if status != Status::Ready {
            assert!(rt
                .save_file_export(task.attempt_id, |_| async { panic!("offered") }, || {})
                .await
                .is_err());
            // 原地重试换用新的编号。
            assert_eq!(download(&rt, 2, UNPROVEN).await.status, Status::Ready);
        }
    }
}

#[tokio::test]
async fn cancel_retry_and_late_results_never_touch_the_newer_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let first = request(&rt, 1).await;
    let (mut old, source) = begin(&rt, first.clone()).unwrap();
    assert_eq!(
        begin(&rt, request(&rt, 9).await).err(),
        Some("already_started")
    );
    let id = old.task.attempt_id.clone();
    rt.cancel_file_export(id.clone()).await.unwrap();
    assert_eq!(only(&rt).await.status, Status::Cancelled);
    assert_eq!(
        old.run(source, std::future::pending::<Basis>(), transfer)
            .await,
        Err("cancelled")
    );
    let retried = download(&rt, 2, UNPROVEN).await;
    old.finish(Ok(()));
    let row = only(&rt).await;
    assert_eq!(row.attempt_id, retried.attempt_id);
    assert_eq!(row.status, Status::Ready);
    assert!(!Registry::progress(&rt.state, &id, 1, 2));
    // 重试之后才到达的旧请求不能替换当前任务。
    assert_eq!(begin(&rt, first).err(), Some("already_started"));
    // 放弃尚未保存的文件。
    rt.cancel_file_export(row.attempt_id.clone()).await.unwrap();
    assert_eq!(only(&rt).await.status, Status::Cancelled);
    assert!(!private(&rt, &row).exists());

    // 任务被中断时不会停在下载中。
    let (attempt, _) = begin(&rt, request(&rt, 3).await).unwrap();
    drop(attempt);
    let row = only(&rt).await;
    assert_eq!(
        (row.status, row.reason),
        (Status::Failed, Some("interrupted"))
    );
}

#[tokio::test]
async fn a_replaced_or_tampered_file_is_not_written_and_restart_keeps_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    for (n, replace) in [(1, false), (2, true)] {
        publish(&rt, 12);
        let task = download(&rt, n, UNPROVEN).await;
        if replace {
            publish(&rt, 13);
        } else {
            fs::write(private(&rt, &task).join(READY), b"other").unwrap();
        }
        let refused = rt
            .save_file_export(
                task.attempt_id.clone(),
                |_| async { panic!("wrote") },
                || {},
            )
            .await;
        assert_eq!(refused.unwrap_err(), STALE);
        let row = only(&rt).await;
        assert_eq!((row.status, row.reason), (Status::Blocked, Some(STALE)));
        assert!(!private(&rt, &row).exists());
    }
    publish(&rt, 12);
    let task = download(&rt, 3, UNPROVEN).await;
    let left = private(&rt, &task);
    assert!(left.exists());
    assert!(rt.shutdown().await);
    drop(rt);
    let rt = runtime(&dir);
    assert!(rt.file_exports().await.unwrap().tasks.is_empty());
    assert!(!left.exists());
}

#[tokio::test]
async fn requests_need_a_current_listed_file_and_are_separate_from_apk_selections() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let good = request(&rt, 1).await;
    for (app, key, id) in [
        (
            "acme/other",
            good.file_key.as_str(),
            good.attempt_id.as_str(),
        ),
        (APP, &"a".repeat(64), &good.attempt_id),
        (APP, &good.file_key, "../escape"),
        (
            "https://github.com/acme/tool",
            &good.file_key,
            &good.attempt_id,
        ),
    ] {
        let forged = StartExport {
            app_id: app.into(),
            file_key: key.into(),
            attempt_id: id.into(),
            previous_attempt_id: None,
        };
        assert_eq!(begin(&rt, forged).err(), Some(STALE));
    }
    for key in ["url", "path", "sha256", "selectionKey"] {
        let mut wire = json!({"appId":APP,"fileKey":good.file_key,"attemptId":good.attempt_id});
        assert!(serde_json::from_value::<StartExport>(wire.clone()).is_ok());
        wire[key] = json!("forged");
        assert!(serde_json::from_value::<StartExport>(wire).is_err());
    }
    let as_apk = serde_json::from_value(
        json!({"appId":APP,"selectionKey":good.file_key,"attemptId":good.attempt_id}),
    )
    .unwrap();
    let device = crate::services::AndroidDevice {
        system_version: "16".into(),
        abis: vec!["arm64-v8a".into()],
    };
    assert!(rt
        .start_apk_download(as_apk, device, |_| async { None }, || {})
        .await
        .is_err());
    // 过期详情仍可阅读，但要刷新后才能下载。
    rt.state
        .db()
        .unwrap()
        .exec_write("UPDATE app_details SET cached_at=1 WHERE app_id=?1", [APP])
        .unwrap();
    assert_eq!(begin(&rt, good).err(), Some(STALE));
    assert!(rt.file_exports().await.unwrap().tasks.is_empty());
}

#[tokio::test]
async fn stopping_a_save_keeps_the_file_and_only_names_that_save() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let id = download(&rt, 1, UNPROVEN).await.attempt_id;
    // 没有正在进行的保存时不影响等待保存的文件。
    assert_eq!(rt.stop_saving_export(id.clone()).await.unwrap().0, None);

    // 复核期间取消：第一次通知发生在复核之前，之后不再打开选择器。
    let (state, stop) = (rt.state.clone(), id.clone());
    let once = std::sync::atomic::AtomicBool::new(false);
    rt.save_file_export(
        id.clone(),
        |_| async { panic!("picker opened after the save was cancelled") },
        move || {
            if !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                let save = Registry::access(&state, |r| Ok(r.stop_saving(&stop))).unwrap();
                assert!(save.is_some());
            }
        },
    )
    .await
    .unwrap();
    let row = only(&rt).await;
    assert_eq!((row.status, row.reason), (Status::Ready, None));
    assert!(private(&rt, &row).join(READY).is_file());

    // 已交给壳：返回同一个编号，写入由壳中止。放弃文件的请求不打断它。
    let (state, stop) = (rt.state.clone(), id.clone());
    rt.save_file_export(
        id.clone(),
        move |file| async move {
            Registry::access(&state, |r| {
                r.cancel(&state, &stop);
                assert_eq!(r.tasks[0].status, Status::Saving);
                assert_eq!(r.stop_saving(&stop), Some(file.save));
                Ok(())
            })
            .unwrap();
            Some(SaveReceipt::Cancelled)
        },
        || {},
    )
    .await
    .unwrap();
    // 前一次的取消不影响再次保存。
    let row = save_with(&rt, &id, saved(BODY)).await;
    assert_eq!((row.status, row.reason), (Status::Saved, None));
    assert_eq!(rt.stop_saving_export(id).await.unwrap().0, None);
}

#[tokio::test]
async fn files_of_a_private_repository_are_listed_but_cannot_be_exported() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let task = download(&rt, 1, UNPROVEN).await;
    let earlier = request(&rt, 2).await;
    {
        let db = rt.state.db().unwrap();
        let mut detail = db.get_app_detail(APP, None).unwrap().unwrap();
        detail.is_private = true;
        db.save_app_detail(APP, &detail).unwrap();
    }
    let files = rt
        .detail()
        .browse_detail(APP, BrowseMode::Cached)
        .await
        .unwrap()
        .files
        .unwrap();
    assert!(files.private && !files.incomplete);
    assert_eq!(files.files.len(), 1);
    assert!(files.files[0].key.is_none());
    assert_eq!(begin(&rt, earlier).err(), Some(STALE));
    assert_eq!(
        rt.save_file_export(task.attempt_id, |_| async { panic!("wrote") }, || {})
            .await
            .unwrap_err(),
        STALE
    );
}

#[tokio::test]
async fn files_of_an_unproven_repository_leave_with_the_account() {
    const BUILDS: &str = "acme/builds";
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    let mut item = crate::services::tests::sample_item(APP);
    item.release_repo = Some(BUILDS.into());
    rt.state
        .catalog
        .apply_remote_manifest(&rt.state.db().unwrap(), &[item], None)
        .unwrap();
    publish_from(&rt, 12, BUILDS, true);
    let task = download(&rt, 1, UNPROVEN).await;
    assert_eq!(
        (task.status, task.release_repo.as_str()),
        (Status::Ready, BUILDS)
    );
    assert!(!serde_json::to_string(&task).unwrap().contains("account"));
    let dir = private(&rt, &task);
    assert!(dir.exists());
    let before = rt.file_exports().await.unwrap().revision;
    rt.state.signals.replace_oauth_session(None);
    let after = rt.file_exports().await.unwrap();
    assert!(after.tasks.is_empty() && after.revision > before);
    assert!(!dir.exists());
    // 正在下载的同样停止，晚到的结果不会让它重新出现。
    let (mut attempt, source) = begin(&rt, request(&rt, 2).await).unwrap();
    rt.state.signals.replace_oauth_session(None);
    assert!(rt.file_exports().await.unwrap().tasks.is_empty());
    let result = attempt
        .run(source, std::future::ready(UNPROVEN), transfer)
        .await;
    let dir = attempt.dir.clone();
    attempt.finish(result);
    assert!(rt.file_exports().await.unwrap().tasks.is_empty());
    assert!(!dir.exists());
}

#[tokio::test]
async fn a_document_with_content_is_refused_and_the_file_can_go_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(&dir);
    publish(&rt, 12);
    let task = download(&rt, 1, UNPROVEN).await;
    let row = save_with(&rt, &task.attempt_id, Some(SaveReceipt::Occupied)).await;
    assert_eq!(
        (row.status, row.reason),
        (Status::Ready, Some("target_occupied"))
    );
    let row = save_with(&rt, &task.attempt_id, saved(BODY)).await;
    assert_eq!((row.status, row.reason), (Status::Saved, None));
}
