//! Exercise the real install engine with verified archive bytes and a separate
//! SQLite writer changing only the revision between publication and commit.
use super::{InstallEngine, InstallMode, InstallRequest};
use crate::installer::{
    activity,
    leftovers::{History, HistoryAction},
    InstallerHost, TestInstallerHost,
};
use std::{fs, io::Write, os::unix::process::ExitStatusExt, path::Path, process::Command};
use yezi_db::Database;
use yezi_net::test_support::{serve, Reply};

const APP: &str = "fixture/tool";

fn archive(program: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("tool", options.unix_permissions(0o755))
        .unwrap();
    zip.write_all(&fs::read(program).unwrap()).unwrap();
    zip.start_file("application-data.txt", options).unwrap();
    zip.write_all(program.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

async fn install(
    host: &TestInstallerHost,
    release: &str,
    program: &str,
    mode: InstallMode,
) -> Result<yezi_model::models::InstalledApp, String> {
    let host_target = crate::installer::local_target_host();
    let arch = host_target.arch.as_str();
    let payload = archive(program);
    let length = payload.len();
    let sha = yezi_model::sha256_digest_hex(&payload);
    let server = serve(move |_| Reply::ok(payload.clone())).await;
    let detail = serde_json::from_value(serde_json::json!({
        "id": APP, "name": "tool", "owner": "fixture", "repo": "tool", "icon": "",
        "icon_bg": "", "description": "", "category": "", "category_name": "",
        "license": "", "stars": 0, "forks": 0, "latest_version": release,
        "is_verified": false, "platforms": ["linux"], "readme_markdown": "", "changelog": "",
        "releases": [{
            "name": format!("tool-{release}-linux-{arch}.zip"), "size_bytes": length,
            "os": "linux", "arch": arch, "kind": "portable_zip",
            "download_url": format!("{}/archive", server.base), "sha256": sha,
        }]
    }))
    .unwrap();
    host.db().unwrap().save_app_detail(APP, &detail).unwrap();
    InstallEngine::install_or_update_with_env(
        None,
        host,
        InstallRequest {
            app_id: APP.into(),
            mode,
            ..Default::default()
        },
        host_target,
    )
    .await
    .map_err(|e| e.to_string())
}

fn open(root: &Path) -> TestInstallerHost {
    let mut host = TestInstallerHost::new(Database::open(root.join("install.db")).unwrap());
    host.data_dir = Some(root.to_owned());
    for dir in ["downloads", "portable"] {
        fs::create_dir_all(root.join(dir)).unwrap();
        host.db()
            .unwrap()
            .set_setting(
                if dir == "downloads" {
                    "download_dir"
                } else {
                    "portable_dir"
                },
                root.join(dir).to_str().unwrap(),
            )
            .unwrap();
    }
    host
}

#[tokio::test]
#[ignore = "set YEZI_TEST_SMALL_TMPFS to a private, executable 1 MiB tmpfs"]
async fn out_of_space_during_staging_preserves_running_version_and_allows_retry() {
    use rustix::fs::{statfs, statvfs};
    const TMPFS_MAGIC: rustix::fs::FsWord = 0x0102_1994;
    let mount = std::path::PathBuf::from(std::env::var_os("YEZI_TEST_SMALL_TMPFS").unwrap());
    assert_eq!(statfs(&mount).unwrap().f_type, TMPFS_MAGIC);
    let space = statvfs(&mount).unwrap();
    assert_eq!(space.f_blocks * space.f_frsize, 1024 * 1024);
    let dir = tempfile::tempdir_in(mount).unwrap();
    let data = tempfile::tempdir().unwrap();
    let host = open(data.path());
    host.db()
        .unwrap()
        .set_setting("portable_dir", dir.path().to_str().unwrap())
        .unwrap();
    let old = install(&host, "1.0.0", "/bin/true", InstallMode::Install)
        .await
        .unwrap();
    let entry = Path::new(&old.install_path);
    assert!(entry.starts_with(dir.path()));
    let notes = entry.with_file_name("notes.txt");
    fs::write(&notes, b"mine").unwrap();
    let before = host.db().unwrap().installation(APP).unwrap();
    let mut fill = tempfile::tempfile_in(dir.path()).unwrap();
    let err = fill.write_all(&vec![0; 1024 * 1024]).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::StorageFull);
    let failure = install(&host, "2.0.0", "/bin/false", InstallMode::Update)
        .await
        .unwrap_err();
    assert!(
        failure.contains("os error 28") || failure.contains("空间"),
        "{failure}"
    );
    assert!(Command::new(entry).status().unwrap().success());
    assert_eq!(fs::read(&notes).unwrap(), b"mine");
    assert_eq!(host.db().unwrap().installation(APP).unwrap(), before);
    assert_eq!(
        host.db()
            .unwrap()
            .installation_history_page(0, 10)
            .unwrap()
            .len(),
        1
    );
    drop(fill);
    let updated = install(&host, "2.0.0", "/bin/false", InstallMode::Update)
        .await
        .unwrap();
    assert_eq!(updated.version, "2.0.0");
    assert_eq!(fs::read(&notes).unwrap(), b"mine");
    assert!(!Command::new(entry).status().unwrap().success());
}

#[tokio::test]
async fn revision_conflict_after_real_publish_restores_runnable_old_portable() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let mut host = open(&root);
    let first = install(&host, "1.0.0", "/bin/true", InstallMode::Install)
        .await
        .unwrap();
    let installed = Path::new(&first.install_path);
    assert!(Command::new(installed).status().unwrap().success());
    let user_file = installed.with_file_name("notes.txt");
    fs::write(&user_file, b"do not delete").unwrap();
    let prior = host.db().unwrap().installation(APP).unwrap();
    let revision = host.db().unwrap().installation_revision(APP).unwrap();
    host.after_publication = |state, id, path| {
        assert!(
            !Command::new(path).status().unwrap().success(),
            "v2 must already be live"
        );
        let db = Database::open(state.data_dir.as_ref().unwrap().join("install.db")).unwrap();
        db.exec_write(
            "UPDATE installation_revisions SET revision=revision+1 WHERE app_id=?1",
            [id],
        )
        .unwrap();
    };

    let error = install(&host, "2.0.0", "/bin/false", InstallMode::Update)
        .await
        .unwrap_err();
    assert!(!error.contains("尚未恢复"), "{error}");
    assert!(
        Command::new(installed).status().unwrap().success(),
        "v1 must be runnable again"
    );
    assert_eq!(fs::read(&user_file).unwrap(), b"do not delete");
    let db = host.db().unwrap();
    assert_eq!(
        db.get_managed_record(APP).unwrap().unwrap().version,
        "1.0.0"
    );
    assert_eq!(db.installation(APP).unwrap(), prior);
    assert_eq!(
        db.installation_revision(APP).unwrap(),
        revision + 1,
        "must not undo the other writer"
    );
    assert!(fs::read_dir(root.join("portable"))
        .unwrap()
        .all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".yezi-portable-recovery-")));
}

#[tokio::test]
async fn explicit_reinstall_preserves_the_old_location_and_binds_a_new_instance() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let host = open(&root);
    let first = install(&host, "1.0.0", "/bin/true", InstallMode::Install)
        .await
        .unwrap();
    let instance = host.db().unwrap().installation(APP).unwrap();
    let revision = host.db().unwrap().installation_revision(APP).unwrap();
    let other = root.join("other-portable");
    fs::create_dir(&other).unwrap();
    host.db()
        .unwrap()
        .set_setting("portable_dir", other.to_str().unwrap())
        .unwrap();

    let next = install(&host, "2.0.0", "/bin/false", InstallMode::Install)
        .await
        .unwrap();
    assert!(Path::new(&next.install_path).starts_with(&other));
    assert!(Command::new(first.install_path).status().unwrap().success());
    assert!(!Command::new(next.install_path).status().unwrap().success());
    let db = host.db().unwrap();
    assert_eq!(db.installation_revision(APP).unwrap(), revision + 2);
    assert_ne!(
        db.installation(APP).unwrap().installation_id,
        instance.installation_id
    );
    assert!(db.pending_install_publications(APP).unwrap().is_empty());
}

#[tokio::test]
async fn portable_recovery_child_fixture() {
    let Some(root) = std::env::var_os("YEZI_TEST_PUBLICATION_ROOT") else {
        return;
    };
    let mut host = open(Path::new(&root));
    host.after_publication = |_, _, _| super::super::publication::test_crash_at("after-switch");
    install(&host, "2.0.0", "/bin/false", InstallMode::Update)
        .await
        .unwrap();
    panic!("configured interruption did not occur");
}

fn reboot_and_recover(root: &Path) -> TestInstallerHost {
    let host = open(root);
    super::super::startup::reconcile(&host).unwrap();
    super::super::startup::reconcile(&host).unwrap();
    host
}

#[tokio::test]
async fn real_process_exits_survive_at_each_boundary_and_blocked_rollback_retries() {
    for point in [
        "before-switch",
        "old-parked",
        "after-switch",
        "after-commit",
        "blocked",
        "blocked-rename",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let host = open(&root);
        let first = install(&host, "1.0.0", "/bin/true", InstallMode::Install)
            .await
            .unwrap();
        let baseline = host.db().unwrap().installation_history_page(0, 10).unwrap();
        assert_eq!(baseline.len(), 1, "{point}");
        assert_eq!(baseline[0].kind, activity::KIND);
        let program = Path::new(&first.install_path);
        let user = program.with_file_name("user.txt");
        fs::write(&user, b"user data").unwrap();
        drop(host);

        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "installer::engine::publication_engine_tests::portable_recovery_child_fixture",
                "--nocapture",
            ])
            .env("YEZI_TEST_PUBLICATION_ROOT", &root)
            .env(
                "YEZI_TEST_PUBLICATION_CRASH",
                if point.starts_with("blocked") {
                    "after-switch"
                } else {
                    point
                },
            )
            .output()
            .unwrap();
        assert_eq!(
            child.status.signal(),
            Some(9),
            "{point}: {}
{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );

        if point == "blocked" {
            let unrelated = program.with_file_name("new-user-file.txt");
            fs::write(&unrelated, b"new after publication").unwrap();
            let host = reboot_and_recover(&root);
            let db = host.db().unwrap();
            assert_eq!(db.pending_install_publications(APP).unwrap().len(), 1);
            assert_eq!(fs::read(&unrelated).unwrap(), b"new after publication");
            assert!(root.join("portable").read_dir().unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".yezi-portable-recovery-")));
            drop(db);
            drop(host);
            fs::remove_file(&unrelated).unwrap();
        }

        if point == "blocked-rename" {
            let ids = Database::open(root.join("install.db"))
                .unwrap()
                .pending_install_publications(APP)
                .unwrap();
            assert_eq!(ids.len(), 1);
            let obstruction = program
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .join(format!(".yezi-install-rejected-{}", ids[0]));
            fs::create_dir(&obstruction).unwrap();
            fs::write(obstruction.join("owner.txt"), b"do not overwrite").unwrap();
            let host = reboot_and_recover(&root);
            assert_eq!(
                host.db()
                    .unwrap()
                    .pending_install_publications(APP)
                    .unwrap(),
                ids
            );
            assert_eq!(
                fs::read(obstruction.join("owner.txt")).unwrap(),
                b"do not overwrite"
            );
            assert!(!Command::new(program).status().unwrap().success());
            fs::remove_file(obstruction.join("owner.txt")).unwrap();
            fs::remove_dir(obstruction).unwrap();
        }

        let host = reboot_and_recover(&root);
        let db = host.db().unwrap();
        let committed = point == "after-commit";
        assert!(
            db.pending_install_publications(APP).unwrap().is_empty(),
            "{point}"
        );
        assert_eq!(
            db.get_managed_record(APP).unwrap().unwrap().version,
            if committed { "2.0.0" } else { "1.0.0" },
            "{point}"
        );
        assert_eq!(
            Command::new(program).status().unwrap().success(),
            !committed,
            "{point}"
        );
        assert_eq!(fs::read(&user).unwrap(), b"user data", "{point}");
        let history = db.installation_history_page(0, 10).unwrap();
        // Recovery must preserve the original install, including its identity and timestamp.
        let original = history.iter().find(|row| row.id == baseline[0].id).unwrap();
        assert_eq!(original.detail, baseline[0].detail, "{point}");
        let activity: Vec<History> = history
            .iter()
            .filter(|row| row.kind == activity::KIND)
            .map(|row| serde_json::from_str(&row.detail).unwrap())
            .collect();
        assert_eq!(activity.len(), if committed { 2 } else { 1 }, "{point}");
        let initial = activity.last().unwrap();
        assert_eq!(initial.action, Some(HistoryAction::Install));
        assert_eq!(initial.version.as_deref(), Some("1.0.0"));
        assert_eq!(initial.previous_version, None);
        if committed {
            let update = &activity[0];
            assert_eq!(update.action, Some(HistoryAction::Update));
            assert_eq!(update.previous_version.as_deref(), Some("1.0.0"));
            assert_eq!(update.version.as_deref(), Some("2.0.0"));
            assert_eq!(history.len(), 3);
            let previous = history.iter().find(|row| row.kind == "previous").unwrap();
            let previous: History = serde_json::from_str(&previous.detail).unwrap();
            assert_eq!(previous.status, "available");
        } else {
            assert_eq!(history.len(), 1, "{point}");
            assert!(
                root.join("portable").read_dir().unwrap().all(|e| !e
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".yezi-portable-recovery-")),
                "{point}"
            );
        }
    }
}
