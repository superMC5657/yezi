//! Only the process boundary is redirected. Never call pkexec or use the host dpkg database.
use crate::installer::{
    engine::EngineEnv, leftovers::Outcome, managed, InstallEngine, InstallMode, InstallRequest,
    InstallerHost, TestInstallerHost,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use yezi_model::models::{AppDetail, DownloadState};
use yezi_net::test_support::{serve, Reply};

tokio::task_local! {static ROOT: PathBuf;}
tokio::task_local! {static INDEPENDENT_PACKAGE_UPDATE: PathBuf;}
tokio::task_local! {static STOP_AT: (bool, std::sync::Arc<tokio::sync::Notify>);}
#[derive(Clone)]
struct HandoffProbe {
    action: &'static str,
    fd: std::sync::Arc<std::sync::Mutex<Option<(PathBuf, u64, u64)>>>,
    seen: std::sync::Arc<tokio::sync::Notify>,
    release: std::sync::Arc<tokio::sync::Notify>,
    pause: bool,
}
impl HandoffProbe {
    fn new(action: &'static str, pause: bool) -> Self {
        Self {
            action,
            pause,
            fd: Default::default(),
            seen: Default::default(),
            release: Default::default(),
        }
    }
    async fn fixture(&self, path: &Path) -> crate::AppResult<()> {
        use std::os::unix::fs::MetadataExt;
        let m = fs::metadata(path)?;
        *self.fd.lock().unwrap() = Some((path.into(), m.dev(), m.ino()));
        self.seen.notify_one();
        if self.pause {
            self.release.notified().await;
        }
        let argv = match self.action {
            "missing" => vec!["/nonexistent-yezi-handoff-test".to_string()],
            "signal" => vec!["/bin/sh".into(), "-c".into(), "kill -TERM $$".into()],
            n => vec!["/bin/sh".into(), "-c".into(), format!("exit {n}")],
        };
        super::super::platform::linux::run_pkexec_package_installer(&argv, "dpkg", "deb").await?;
        Ok(())
    }
    fn closed(&self) {
        use std::os::unix::fs::MetadataExt;
        let f = self.fd.lock().unwrap();
        let (p, dev, ino) = f.as_ref().expect("handoff witnessed");
        assert!(
            fs::metadata(p).map_or(true, |m| m.dev() != *dev || m.ino() != *ino),
            "{} stale descriptor {}",
            self.action,
            p.display()
        );
    }
}
tokio::task_local! {static HANDOFF_PROBE: HandoffProbe;}
async fn controlled_pause(after: bool) {
    if let Ok((point, notice)) = STOP_AT.try_with(Clone::clone) {
        if point == after {
            notice.notify_one();
            std::future::pending::<()>().await
        }
    }
}
const APP: &str = "acme/orca";

pub(super) fn sandbox_dpkg(root: &Path) -> Command {
    assert!(root.ends_with("isolated-root") && root.is_absolute());
    assert_eq!(root.canonicalize().unwrap(), root);
    assert!(root.join("var/lib/dpkg/status").is_file());
    let mut command = super::system::command("/usr/bin/dpkg");
    command
        .arg(format!("--root={}", root.display()))
        .arg(format!("--admindir={}/var/lib/dpkg", root.display()))
        .arg(format!("--log={}/dpkg.log", root.display()))
        .arg("--force-not-root");
    command
}

fn deb(root: &Path, package: &str, version: &str, arch: &str, extra: &str) -> Vec<u8> {
    let source = tempfile::tempdir_in(root).unwrap();
    let folder = source.path().join("source");
    for d in ["DEBIAN", "usr/bin", "usr/share/applications"] {
        fs::create_dir_all(folder.join(d)).unwrap();
    }
    fs::write(folder.join("DEBIAN/control"),format!("Package: {package}\nVersion: {version}\nArchitecture: {arch}\n{extra}Maintainer: Fixture <fixture@example.invalid>\nDescription: Fixture\n")).unwrap();
    let editor = if version == "1:1.6.0-1" {
        "renamed-editor"
    } else {
        "real-editor"
    };
    for name in ["abc-tool", editor] {
        let path = folder.join("usr/bin").join(name);
        let program = if name == "abc-tool" {
            "#!/bin/sh\nprintf wrong > helper.tmp && /usr/bin/mv helper.tmp helper-ran\n"
        } else {
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > argv.tmp && /usr/bin/mv argv.tmp argv-seen\n"
        };
        fs::write(&path, program).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(
        folder.join("usr/share/applications/editor.desktop"),
        format!("[Desktop Entry]\nType=Application\nName=Editor\nExec={editor} --mode \"two words\" %U %c\n"),
    )
    .unwrap();
    fs::write(
        folder.join("usr/share/applications/000-prefs.desktop"),
        "[Desktop Entry]\nType=Application\nName=Editor Preferences\nExec=abc-tool --preferences\n",
    )
    .unwrap();
    if matches!(package, "single-cli" | "double-cli") {
        fs::remove_dir_all(folder.join("usr/share/applications")).unwrap();
        if package == "single-cli" {
            fs::remove_file(folder.join("usr/bin/abc-tool")).unwrap();
        }
    }
    if package == "unsupported-launch" {
        fs::remove_file(folder.join("usr/share/applications/000-prefs.desktop")).unwrap();
        fs::remove_file(folder.join("usr/bin/abc-tool")).unwrap();
        fs::write(folder.join("usr/share/applications/editor.desktop"),"[Desktop Entry]\nType=Application\nName=Editor\nExec=env EDITOR_PROFILE=studio real-editor --required\n").unwrap();
    }
    if package == "postinst-fixture" {
        // A normal maintainer script inside the disposable root: whether dpkg
        // cannot set up its isolated interpreter or observes its nonzero exit,
        // it must report a configuration failure, not a completed install.
        let script = folder.join("DEBIAN/postinst");
        fs::write(&script, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let target = root.join("fixture.deb");
    assert!(Command::new("/usr/bin/dpkg-deb")
        .arg("--build")
        .arg(folder)
        .arg(&target)
        .status()
        .unwrap()
        .success());
    fs::read(target).unwrap()
}

fn install_dependency(dir: &Path, root: &Path) {
    let dep = dir.join("dependency");
    fs::create_dir_all(dep.join("DEBIAN")).unwrap();
    fs::write(dep.join("DEBIAN/control"),"Package: missing-fixture-dep\nVersion: 1.0\nArchitecture: all\nMaintainer: Fixture <fixture@example.invalid>\nDescription: fixture dependency\n").unwrap();
    let archive = dir.join("dependency.deb");
    assert!(Command::new("/usr/bin/dpkg-deb")
        .arg("--build")
        .arg(&dep)
        .arg(&archive)
        .status()
        .unwrap()
        .success());
    assert!(sandbox_dpkg(root)
        .args(["-i", "--"])
        .arg(&archive)
        .status()
        .unwrap()
        .success());
}
async fn run(
    host: &TestInstallerHost,
    mode: InstallMode,
    bytes: Vec<u8>,
    expect_runner: bool,
) -> crate::AppResult<yezi_model::models::InstalledApp> {
    run_for(host, mode, bytes, expect_runner, APP).await
}
async fn run_for(
    host: &TestInstallerHost,
    mode: InstallMode,
    bytes: Vec<u8>,
    expect_runner: bool,
    app_id: &str,
) -> crate::AppResult<yezi_model::models::InstalledApp> {
    let digest = yezi_model::sha256_digest_hex(&bytes);
    let server = serve(move |_| Reply::ok(bytes.clone())).await;
    let mut detail: AppDetail = serde_json::from_value(serde_json::json!({
        "id":app_id,"name":"Orca","repo":"orca","owner":"acme","icon":"","icon_bg":"","description":"",
        "stars":0,"forks":0,"license":"MIT","category":"","category_name":"","platforms":["linux"],
        "latest_version":"2.0.0","is_verified":true,"readme_markdown":"","changelog":"",
        "releases":[{"name":"review-ide_2.0.0_all.deb","download_url":format!("{}/pkg.deb",server.base),
            "size_bytes":5000000,"kind":"deb","os":"linux","arch":"universal","sha256":digest}]
    })).unwrap();
    if mode == InstallMode::Update {
        // A second build sorts first and would fail before the expected package was fetched.
        let mut other = detail.releases[0].clone();
        other.name = "aaa-edition_2.0.0_all.deb".into();
        other.sha256 = Some("0".repeat(64));
        detail.releases.insert(0, other);
    }
    host.db().unwrap().save_app_detail(app_id, &detail).unwrap();
    let env = EngineEnv {
        run_external_installer: if expect_runner {
            |path, _, _| {
                Box::pin(async move {
                    assert!(path.starts_with("/proc"));
                    tokio::task::yield_now().await;
                    assert!(fs::write(path, b"changed").is_err());
                    if let Ok(probe) = HANDOFF_PROBE.try_with(Clone::clone) {
                        probe.fixture(path).await?;
                    }
                    controlled_pause(false).await;
                    let root = ROOT.with(Clone::clone);
                    if let Ok(newer) = INDEPENDENT_PACKAGE_UPDATE.try_with(Clone::clone) {
                        assert!(sandbox_dpkg(&root)
                            .args(["-i", "--"])
                            .arg(newer)
                            .status()
                            .unwrap()
                            .success());
                    }
                    let result = sandbox_dpkg(&root)
                        .stderr(std::process::Stdio::piped())
                        .args(["--refuse-downgrade", "-i", "--"])
                        .arg(path)
                        .output()
                        .unwrap();
                    controlled_pause(true).await;
                    if !result.status.success() {
                        return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
                    }
                    Ok(())
                })
            }
        } else {
            |_, _, _| panic!("incompatible package reached the system installer")
        },
        ..EngineEnv::from(yezi_assets::TargetHost::current())
    };
    let root = host.deb.as_ref().unwrap().sandbox.clone().unwrap();
    ROOT.scope(
        root,
        InstallEngine::install_or_update_with_env(
            None,
            host,
            InstallRequest {
                app_id: app_id.into(),
                mode,
                ..Default::default()
            },
            env,
        ),
    )
    .await
}

#[tokio::test]
async fn isolated_dpkg_install_reinstall_upgrade_repair_and_removal() {
    let dir = tempfile::tempdir().unwrap();
    let sandbox = super::sandbox::DebSandbox::new()
        .expect("Debian lifecycle test requires real dpkg, dpkg-deb, dpkg-query and apt-get");
    let root = sandbox.root_path().to_owned();
    let mut host =
        TestInstallerHost::new(yezi_db::Database::open(dir.path().join("app.db")).unwrap());
    host.data_dir = Some(dir.path().to_owned());
    let sys = super::consent::Fixture::sandbox(root.clone());
    host.deb = Some(std::sync::Arc::new(sys));
    let pkg = |name, version, extra| deb(dir.path(), name, version, "all", extra);
    for _ in 0..2 {
        let app = run(
            &host,
            InstallMode::Install,
            pkg("review-ide", "1.0.0", ""),
            true,
        )
        .await
        .unwrap();
        assert_eq!(app.version, "1.0.0");
        assert_eq!(
            Path::new(&app.install_path),
            root.join("usr/bin/real-editor")
        );
        assert_eq!(managed::load_installed_apps(&host).await.unwrap().len(), 1);
    }
    assert!(matches!(
        InstallEngine::uninstall_reviewed(&host, APP, None, false)
            .await
            .unwrap(),
        Outcome::Confirm { .. }
    ));
    let arch = String::from_utf8(
        Command::new("/usr/bin/dpkg")
            .arg("--print-architecture")
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let other_arch = deb(dir.path(), "review-ide", "1.5.0", arch.trim(), "");
    let err = run(&host, InstallMode::Update, other_arch, false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("不匹配"), "{err}");
    for (name, ver) in [("other-edition", "1.5.0"), ("review-ide", "0.9.0")] {
        let err = run(&host, InstallMode::Update, pkg(name, ver, ""), false)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("未执行"), "{err}");
        assert_eq!(
            host.db()
                .unwrap()
                .get_installed_app(APP)
                .unwrap()
                .unwrap()
                .version,
            "1.0.0"
        );
        assert_eq!(host.downloads().snapshot()[0].state, DownloadState::Error);
    }
    let app = run(
        &host,
        InstallMode::Update,
        pkg("review-ide", "1:1.5.0-2", "Priority: optional\n"),
        true,
    )
    .await
    .unwrap();
    assert_eq!(app.version, "1.5.0");
    assert_eq!(
        managed::load_installed_apps(&host).await.unwrap()[0].version,
        "1.5.0"
    );
    assert_eq!(
        host.downloads().snapshot()[0].state,
        DownloadState::Verified
    );
    assert!(
        matches!(InstallEngine::uninstall_reviewed(&host,APP,None,false).await.unwrap(),Outcome::Confirm{package:Some(package),..} if package.contains("review-ide:all 1:1.5.0-2"))
    );
    let original = pkg("review-ide", "1:1.6.0-1", "Depends: missing-fixture-dep\n");
    let err = run(&host, InstallMode::Update, original.clone(), true)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("部分安装"), "{err}");
    assert_eq!(
        host.db()
            .unwrap()
            .get_installed_app(APP)
            .unwrap()
            .unwrap()
            .version,
        "1.5.0"
    );
    assert!(!root.join("usr/bin/real-editor").exists());
    install_dependency(dir.path(), &root);
    assert!(run(
        &host,
        InstallMode::Update,
        pkg("review-ide", "1:1.6.0-1", ""),
        false
    )
    .await
    .is_err());
    let repaired = run(&host, InstallMode::Update, original, true)
        .await
        .unwrap();
    assert_eq!(repaired.version, "1.6.0");
    assert!(managed::launch_installed_app(&host, APP).unwrap());
    let marker = root.join("usr/bin/argv-seen");
    for _ in 0..100 {
        if marker.is_file() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        fs::read_to_string(marker).unwrap(),
        "--mode\ntwo words\nEditor\n"
    );
    assert!(!root.join("usr/bin/helper-ran").exists());
    let exe = root.join("usr/bin/renamed-editor");
    let moved = root.join("parked");
    fs::rename(&exe, &moved).unwrap();
    assert!(managed::load_installed_apps(&host)
        .await
        .unwrap()
        .is_empty());
    let err = managed::launch_installed_app(&host, APP).unwrap_err();
    assert!(err.to_string().contains("程序入口已失效"), "{err}");
    fs::rename(&moved, &exe).unwrap();
    assert_eq!(managed::load_installed_apps(&host).await.unwrap().len(), 1);
    let Outcome::Confirm { token, .. } = InstallEngine::uninstall_reviewed(&host, APP, None, false)
        .await
        .unwrap()
    else {
        panic!("missing preview")
    };
    let outcome = InstallEngine::uninstall_reviewed(&host, APP, Some(token), false)
        .await
        .unwrap();
    assert!(matches!(outcome, Outcome::Done { .. }), "{outcome:?}");
    assert!(!exe.exists());
    assert!(host.db().unwrap().get_installed_app(APP).unwrap().is_none());
}

#[tokio::test]
async fn unique_legacy_cli_launches_and_ambiguous_entries_remain_for_review_after_restart() {
    for (pkg, ok) in [
        ("single-cli", true),
        ("double-cli", false),
        ("unsupported-launch", false),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = super::sandbox::DebSandbox::new().unwrap();
        let db_path = tmp.path().join("app.db");
        let mut state = TestInstallerHost::new(yezi_db::Database::open(db_path.clone()).unwrap());
        state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
            root.root_path().into(),
        )));
        let result = run(
            &state,
            InstallMode::Install,
            deb(tmp.path(), pkg, "1.0", "all", ""),
            true,
        )
        .await;
        if ok {
            let app = result.unwrap();
            assert!(app.install_path.ends_with("/real-editor"));
            assert!(managed::launch_installed_app(&state, APP).unwrap());
        } else {
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("系统包已配置，程序入口待核对"));
        }
        state.db = std::sync::Arc::new(std::sync::Mutex::new(
            yezi_db::Database::open(db_path).unwrap(),
        ));
        super::journal::reconcile(&state).unwrap();
        assert_eq!(
            managed::load_installed_apps(&state).await.unwrap().len(),
            usize::from(ok)
        );
        if !ok {
            assert!(managed::launch_installed_app(&state, APP).is_err());
            let db = state.db().unwrap();
            let reasons=db.query_scalar_opt::<i64,_>("SELECT count(*) FROM uninstall_history WHERE kind='operation' AND detail LIKE '%程序入口待核对%'",[]).unwrap();
            assert_eq!(reasons, Some(1));
        }
    }
}

#[tokio::test]
async fn maintainers_script_failure_and_a_busy_private_dpkg_database_are_not_successes() {
    use std::io::BufRead;
    let tmp = tempfile::tempdir().unwrap();
    let sandbox = super::sandbox::DebSandbox::new().unwrap();
    let root = sandbox.root_path();
    let file = tmp.path().join("app.db");
    let mut state = TestInstallerHost::new(yezi_db::Database::open(file.clone()).unwrap());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        root.into(),
    )));
    // Hold a real POSIX package-manager lock in an independent process at the
    // fixture's absolute root. Do not take the host lock or invoke polkit.
    let lock = root.join("var/lib/dpkg/lock-frontend");
    let mut holder=Command::new("/usr/bin/python3").arg("-c").arg("import fcntl,sys; f=open(sys.argv[1],'a+'); fcntl.lockf(f,fcntl.LOCK_EX); print('ready',flush=True); sys.stdin.read(1)").arg(&lock).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut ready = String::new();
    std::io::BufReader::new(holder.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready.trim(), "ready");
    let failed = run(
        &state,
        InstallMode::Install,
        deb(tmp.path(), "review-ide", "1.0", "all", ""),
        true,
    )
    .await
    .unwrap_err()
    .to_string();
    drop(holder.stdin.take());
    assert!(holder.wait().unwrap().success());
    assert!(failed.to_lowercase().contains("lock"), "{failed}");
    assert!(state
        .db()
        .unwrap()
        .get_managed_record(APP)
        .unwrap()
        .is_none());
    let pkg = deb(tmp.path(), "postinst-fixture", "1.0", "all", "");
    let failed = run(&state, InstallMode::Install, pkg.clone(), true)
        .await
        .unwrap_err()
        .to_string();
    assert!(
        failed.contains("部分安装") && failed.to_lowercase().contains("post-installation"),
        "{failed}"
    );
    assert!(super::System::query(
        &*sandbox,
        super::policy::QUERY,
        &["-W", "-f=${db:Status-Status}", "--", "postinst-fixture"]
    )
    .unwrap()
    .contains("half-configured"));
    let log = fs::read(root.join("dpkg.log")).unwrap();
    state.db = std::sync::Arc::new(std::sync::Mutex::new(
        yezi_db::Database::open(file).unwrap(),
    ));
    super::journal::reconcile(&state).unwrap();
    assert_eq!(
        state.db().unwrap().deb_pending_intents().unwrap()[0].3,
        "deb_partial"
    );
    assert!(managed::load_installed_apps(&state)
        .await
        .unwrap()
        .is_empty());
    assert_eq!(fs::read(root.join("dpkg.log")).unwrap(), log); // no silent replay
}
#[tokio::test]
async fn interrupted_partial_dpkg_is_repairable_only_with_the_original_archive() {
    for external_configures in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let sandbox = super::sandbox::DebSandbox::new().unwrap();
        let path = tmp.path().join("app.db");
        let mut state = TestInstallerHost::new(yezi_db::Database::open(path.clone()).unwrap());
        state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
            sandbox.root_path().into(),
        )));
        let bytes = deb(
            tmp.path(),
            "review-ide",
            "1.0",
            "all",
            "Depends: missing-fixture-dep\n",
        );
        let notice = std::sync::Arc::new(tokio::sync::Notify::new());
        {
            let install = STOP_AT.scope(
                (true, notice.clone()),
                run(&state, InstallMode::Install, bytes.clone(), true),
            );
            tokio::pin!(install);
            tokio::select! {early=&mut install=>panic!("unexpected completion: {early:?}"),()=notice.notified()=>()}
        }
        let query = |key: &str| {
            super::System::query(
                &*sandbox,
                super::policy::QUERY,
                &["-W", key, "--", "review-ide"],
            )
            .unwrap()
        };
        assert_eq!(query("-f=${db:Status-Status}"), "unpacked");
        for _ in 0..2 {
            state.db = std::sync::Arc::new(std::sync::Mutex::new(
                yezi_db::Database::open(path.clone()).unwrap(),
            ));
            super::journal::reconcile(&state).unwrap();
            let db = state.db().unwrap();
            assert_eq!(db.deb_pending_intents().unwrap()[0].3, "deb_partial");
            assert!(db.get_managed_record(APP).unwrap().is_none());
        }
        assert!(run(
            &state,
            InstallMode::Install,
            deb(tmp.path(), "review-ide", "1.0", "all", ""),
            false
        )
        .await
        .is_err());
        install_dependency(tmp.path(), sandbox.root_path());
        if external_configures {
            // A different archive from another installer may have the very same
            // package/arch/version. Its bytes cannot be inferred from the old intent.
            let repacked = deb(
                tmp.path(),
                "review-ide",
                "1.0",
                "all",
                "Priority: optional\n",
            );
            assert_ne!(
                yezi_model::sha256_digest_hex(&repacked),
                yezi_model::sha256_digest_hex(&bytes)
            );
            let external = tmp.path().join("external-rebuild.deb");
            fs::write(&external, repacked).unwrap();
            assert!(sandbox_dpkg(sandbox.root_path())
                .args(["-i", "--"])
                .arg(&external)
                .status()
                .unwrap()
                .success());
            super::journal::reconcile(&state).unwrap();
            assert!(state
                .db()
                .unwrap()
                .get_managed_record(APP)
                .unwrap()
                .is_none());
        }
        let app = run(&state, InstallMode::Install, bytes, !external_configures)
            .await
            .unwrap();
        assert_eq!(query("-f=${db:Status-Status}"), "installed");
        let db = state.db().unwrap();
        assert_eq!(app.asset_sha256.is_empty(), external_configures);
        assert_eq!(app.asset_name.is_empty(), external_configures);
        assert_eq!(
            db.deployed_deb_release(&app).unwrap().is_none(),
            external_configures
        );
        assert_eq!(
            managed::receipt(&db, &app)
                .unwrap()
                .unwrap()
                .ends_with("|unbound"),
            external_configures
        );
        assert!(db.deb_pending_intents().unwrap().is_empty());
    }
}

#[tokio::test]
async fn temporary_package_owner_lookup_errors_preserve_the_last_inventory_result() {
    let tmp = tempfile::tempdir().unwrap();
    let root = super::sandbox::DebSandbox::new().unwrap();
    let mut state =
        TestInstallerHost::new(yezi_db::Database::open(tmp.path().join("app.db")).unwrap());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        root.root_path().into(),
    )));
    let app = run(
        &state,
        InstallMode::Install,
        deb(tmp.path(), "review-ide", "1.0", "all", ""),
        true,
    )
    .await
    .unwrap();
    assert_eq!(managed::load_installed_apps(&state).await.unwrap().len(), 1);
    state.deb.as_ref().unwrap().fail_owner_queries(true);
    let retained = managed::load_installed_apps(&state).await.unwrap();
    assert_eq!(retained.len(), 1);
    assert_eq!(retained[0].install_path, app.install_path);
    state.deb.as_ref().unwrap().fail_owner_queries(false);
    assert_eq!(managed::load_installed_apps(&state).await.unwrap().len(), 1);
}

#[tokio::test]
async fn same_version_interruption_is_not_ownership_and_cannot_replace_a_newer_management_generation(
) {
    let tmp = tempfile::tempdir().unwrap();
    let sandbox = super::sandbox::DebSandbox::new().unwrap();
    let file = tmp.path().join("legacy.db");
    // Open an on-disk, valid pre-lifecycle schema using the real migrations,
    // not an in-memory table already populated with the new journal format.
    let legacy = rusqlite::Connection::open(&file).unwrap();
    legacy.execute_batch("CREATE TABLE user_settings(key TEXT PRIMARY KEY,value TEXT NOT NULL); INSERT INTO user_settings VALUES ('legacy_marker','kept'); PRAGMA user_version=4;").unwrap();
    drop(legacy);
    let mut state = TestInstallerHost::new(yezi_db::Database::open(file.clone()).unwrap());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        sandbox.root_path().into(),
    )));
    let bytes = deb(tmp.path(), "review-ide", "1.0", "all", "");
    let initial = run(&state, InstallMode::Install, bytes.clone(), true)
        .await
        .unwrap();
    let notice = std::sync::Arc::new(tokio::sync::Notify::new());
    {
        let op = STOP_AT.scope(
            (true, notice.clone()),
            run(&state, InstallMode::Update, bytes, true),
        );
        tokio::pin!(op);
        tokio::select! {r=&mut op=>panic!("expected post-dpkg boundary, got {r:?}"),()=notice.notified()=>()}
    }
    state.db = std::sync::Arc::new(std::sync::Mutex::new(
        yezi_db::Database::open(file.clone()).unwrap(),
    ));
    super::journal::reconcile(&state).unwrap();
    {
        let db = state.db().unwrap();
        assert_eq!(
            db.get_setting("legacy_marker").unwrap().as_deref(),
            Some("kept")
        );
        let pending = db.deb_pending_intents().unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].3, "deb_unattributed");
        // The old task cannot adopt a new association even if both instances
        // have exactly the same raw and displayed versions and package id.
        let mut newer = initial.clone();
        newer.app_name = "Explicit newer association".into();
        newer.installed_at += 7;
        managed::record_installed(&db, &newer).unwrap();
        assert!(managed::receipt(&db, &newer).unwrap().is_none());
    }
    let log = fs::read(sandbox.root_path().join("dpkg.log")).unwrap();
    for _ in 0..2 {
        state.db = std::sync::Arc::new(std::sync::Mutex::new(
            yezi_db::Database::open(file.clone()).unwrap(),
        ));
        super::journal::reconcile(&state).unwrap();
        let db = state.db().unwrap();
        let new = db.get_managed_record(APP).unwrap().unwrap();
        assert_eq!(new.app_name, "Explicit newer association");
        assert_eq!(new.version, initial.version);
        assert!(managed::receipt(&db, &new).unwrap().is_none());
        assert!(db.deb_pending_intents().unwrap().is_empty());
        assert_eq!(
            db.query_scalar_opt::<i64, _>(
                "SELECT count(*) FROM lifecycle_operations WHERE status='deb_superseded'",
                []
            )
            .unwrap(),
            Some(1)
        );
    }
    assert_eq!(fs::read(sandbox.root_path().join("dpkg.log")).unwrap(), log);
}

#[tokio::test]
async fn interrupted_authorization_or_post_dpkg_never_invents_an_installation_receipt() {
    let tmp = tempfile::tempdir().unwrap();
    let sandbox = super::sandbox::DebSandbox::new().unwrap();
    let db_path = tmp.path().join("app.db");
    let mut state = TestInstallerHost::new(yezi_db::Database::open(db_path.clone()).unwrap());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        sandbox.root_path().to_owned(),
    )));
    let pkg = deb(tmp.path(), "review-ide", "1.0", "all", "");
    state.db().unwrap().exec_write("CREATE TRIGGER no_record BEFORE INSERT ON lifecycle_operations BEGIN SELECT RAISE(ABORT,'fault injection'); END",[]).unwrap();
    assert!(run(&state, InstallMode::Install, pkg.clone(), false)
        .await
        .is_err());
    state
        .db()
        .unwrap()
        .exec_write("DROP TRIGGER no_record", [])
        .unwrap();
    for after in [false, true] {
        let notice = std::sync::Arc::new(tokio::sync::Notify::new());
        {
            let installation = STOP_AT.scope(
                (after, notice.clone()),
                run(&state, InstallMode::Install, pkg.clone(), true),
            );
            tokio::pin!(installation);
            tokio::select! {
                early=&mut installation => panic!("did not reach selected boundary: {early:?}"),
                ()=notice.notified()=>()
            }
            // Externally visible committed intent, no application row; both the
            // same-process mutex and a second SQLite writer remain available.
            let db = state.db.try_lock().expect("no mutex across authorization");
            assert!(db.get_managed_record(APP).unwrap().is_none());
            assert_eq!(
                db.query_scalar_opt::<i64, _>(
                    "SELECT count(*) FROM lifecycle_operations WHERE status='deb_wait'",
                    []
                )
                .unwrap(),
                Some(1)
            );
            let other = yezi_db::Database::open(db_path.clone()).unwrap();
            other.set_setting("unrelated_wait_probe", "ok").unwrap();
        }
        // Fresh connection and registry stand in for the subsequent process.
        state.db = std::sync::Arc::new(std::sync::Mutex::new(
            yezi_db::Database::open(db_path.clone()).unwrap(),
        ));
        let seen = super::System::query(
            &*sandbox,
            super::policy::QUERY,
            &["-W", "-f=${Version}", "--", "review-ide"],
        );
        assert_eq!(seen.is_ok(), after);
        for _ in 0..2 {
            super::journal::reconcile(&state).unwrap();
            let db = state.db().unwrap();
            assert!(db.get_managed_record(APP).unwrap().is_none());
            assert_eq!(
                db.query_scalar_opt::<i64, _>(
                    "SELECT count(*) FROM lifecycle_operations WHERE status='deb_wait'",
                    []
                )
                .unwrap(),
                Some(0)
            );
            assert_eq!(
                db.query_scalar_opt::<i64, _>(
                    "SELECT count(*) FROM lifecycle_operations WHERE status='deb_unattributed'",
                    []
                )
                .unwrap(),
                Some(i64::from(after))
            );
        }
    }
}

#[test]
fn sealed_archive_survives_source_replacement_until_handoff_ends() {
    use std::os::unix::fs::MetadataExt;
    let t = tempfile::tempdir().unwrap();
    let sandbox = super::sandbox::DebSandbox::new().unwrap();
    let data = deb(t.path(), "review-ide", "1.0", "all", "");
    let source = t.path().join("fixture.deb");
    let archive =
        super::Archive::prepare(&*sandbox, &source, &yezi_model::sha256_digest_hex(&data)).unwrap();
    let handle = archive.path.clone();
    let inode = fs::metadata(&handle).unwrap().ino();
    fs::write(source, b"replacement").unwrap();
    assert_eq!(fs::read(&handle).unwrap(), data);
    assert!(fs::write(&handle, b"changed").is_err());
    drop(archive);
    assert_ne!(fs::metadata(handle).ok().map(|m| m.ino()), Some(inode));
}

#[tokio::test]
async fn hidden_or_unreadable_dpkg_state_never_authorizes_a_downgrade() {
    let dir = tempfile::tempdir().unwrap();
    let system = super::sandbox::DebSandbox::new().unwrap();
    let root = system.root_path();
    let mut state =
        TestInstallerHost::new(yezi_db::Database::open(dir.path().join("app.db")).unwrap());
    state.data_dir = Some(dir.path().into());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        root.into(),
    )));
    let pkg = |version| deb(dir.path(), "review-ide", version, "all", "");
    run(&state, InstallMode::Install, pkg("3.0-1"), true)
        .await
        .unwrap();
    state
        .db()
        .unwrap()
        .publish_inventory(&[APP.to_owned()], &[]);
    assert!(state
        .db()
        .unwrap()
        .get_installed_app(APP)
        .unwrap()
        .is_none());
    let older = pkg("1.0-9");
    assert!(run(&state, InstallMode::Install, older.clone(), false)
        .await
        .is_err());
    assert_eq!(
        super::System::query(
            &*system,
            super::policy::QUERY,
            &["-W", "-f=${Version}", "--", "review-ide"]
        )
        .unwrap(),
        "3.0-1"
    );
    // Unknown database is not an empty one. Only this temporary fixture is changed.
    let status = root.join("var/lib/dpkg/status");
    let backup = root.join("work/test-status-backup");
    fs::rename(&status, &backup).unwrap();
    let failed = run(&state, InstallMode::Install, older, false).await;
    fs::rename(&backup, &status).unwrap();
    assert!(failed.is_err());
    assert_eq!(
        state
            .db()
            .unwrap()
            .get_managed_record(APP)
            .unwrap()
            .unwrap()
            .version,
        "3.0"
    );
}

#[tokio::test]
async fn external_install_and_change_during_consent_never_downgrade() {
    let dir = tempfile::tempdir().unwrap();
    let system = super::sandbox::DebSandbox::new().unwrap();
    let root = system.root_path();
    let mut state =
        TestInstallerHost::new(yezi_db::Database::open(dir.path().join("app.db")).unwrap());
    state.data_dir = Some(dir.path().into());
    state.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        root.into(),
    )));
    let pkg = |v| deb(dir.path(), "review-ide", v, "all", "");
    let install_file = |path: &Path| {
        assert!(sandbox_dpkg(root)
            .args(["-i", "--"])
            .arg(path)
            .status()
            .unwrap()
            .success());
    };
    fs::write(dir.path().join("three.deb"), pkg("1:3.0-1")).unwrap();
    install_file(&dir.path().join("three.deb"));
    let err = run(&state, InstallMode::Install, pkg("1:3.0~rc1-1"), false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("降级"), "{err}");
    // Simulate a second legitimate package manager finishing an upgrade while
    // the regular installer waits for consent. The final guard is dpkg's own.
    fs::write(dir.path().join("four.deb"), pkg("1:4.0-1")).unwrap();
    let probe = HandoffProbe::new("0", false);
    let err = HANDOFF_PROBE
        .scope(
            probe.clone(),
            INDEPENDENT_PACKAGE_UPDATE.scope(
                dir.path().join("four.deb"),
                run(&state, InstallMode::Install, pkg("1:3.0-2"), true),
            ),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("版本与 deb 归档不符"), "{err}");
    probe.closed();
    assert_eq!(state.downloads().snapshot()[0].state, DownloadState::Error);
    let lease = state.install_locks.try_acquire(APP).unwrap();
    lease.lock_package("review-ide:all").unwrap();
    drop(lease);
    let actual = super::System::query(
        &*system,
        super::policy::QUERY,
        &["-W", "-f=${Version}", "--", "review-ide"],
    )
    .unwrap();
    assert_eq!(actual, "1:4.0-1");
    assert!(state
        .db()
        .unwrap()
        .get_installed_app(APP)
        .unwrap()
        .is_none());
}

#[test]
fn non_debian_import_launches_the_selected_program_without_a_dpkg_database() {
    use yezi_model::models::{InstalledApp, VersionSource};
    let isolated = tempfile::tempdir().unwrap();
    let root = isolated.path().join("isolated-root");
    let bins = root.join("usr/bin");
    fs::create_dir_all(&bins).unwrap();
    let mut h =
        TestInstallerHost::new(yezi_db::Database::open(isolated.path().join("app.db")).unwrap());
    h.data_dir = Some(isolated.path().into());
    h.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        root.clone(),
    )));
    // Actual catalog identifiers and two benign executables. No dpkg status,
    // dpkg tool or package configuration exists inside this disposable root.
    let id = "stablyai/orca";
    let seed: Vec<yezi_model::CatalogItem> =
        serde_json::from_str(include_str!("../../../../../assets/data/catalog.json")).unwrap();
    let c = seed.into_iter().find(|c| c.id == id).unwrap();
    h.catalog_items.insert(id.into(), c);
    for key in ["orca", "orca-ide"] {
        let path = bins.join(key);
        fs::write(
            &path,
            format!("#!/bin/sh\nprintf ok > {key}.tmp && /usr/bin/mv {key}.tmp {key}.called\n"),
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let app = |name: &str| InstalledApp {
        app_id: id.into(),
        app_name: "Orca".into(),
        install_method: "system_import".into(),
        install_path: bins.join(name).display().to_string(),
        installed_at: 10,
        version: "1".into(),
        version_source: VersionSource::Auto,
        install_scope: None,
        asset_name: String::new(),
        asset_sha256: String::new(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    };
    managed::record_installed(&h.db().unwrap(), &app("orca")).unwrap();
    assert!(managed::launch_installed_app(&h, id).is_err());
    managed::record_installed(&h.db().unwrap(), &app("orca-ide")).unwrap();
    assert!(managed::launch_installed_app(&h, id).unwrap());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !bins.join("orca-ide.called").exists() {
        assert!(std::time::Instant::now() < until);
        std::thread::yield_now();
    }
    assert!(!bins.join("orca.called").exists());
}

#[tokio::test]
async fn every_handoff_exit_releases_archive_locks_and_publishes_a_terminal_state() {
    for (mode, want) in [
        ("126", DownloadState::Cancelled),
        ("127", DownloadState::Error),
        ("1", DownloadState::Error),
        ("signal", DownloadState::Error),
        ("missing", DownloadState::Error),
        ("0", DownloadState::Verified),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let s = super::sandbox::DebSandbox::new().unwrap();
        let mut h =
            TestInstallerHost::new(yezi_db::Database::open(dir.path().join("app.db")).unwrap());
        h.data_dir = Some(dir.path().into());
        h.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
            s.root_path().into(),
        )));
        let probe = HandoffProbe::new(mode, false);
        let res = HANDOFF_PROBE
            .scope(
                probe.clone(),
                run(
                    &h,
                    InstallMode::Install,
                    deb(dir.path(), "review-ide", "1.0", "all", ""),
                    true,
                ),
            )
            .await;
        assert_eq!(res.is_ok(), mode == "0", "{mode}: {res:?}");
        assert_eq!(h.downloads().snapshot()[0].state, want, "{mode}");
        let g = h.install_locks.try_acquire(APP).unwrap();
        g.lock_package("review-ide:all").unwrap();
        probe.closed();
        assert_eq!(
            h.db().unwrap().get_installed_app(APP).unwrap().is_some(),
            mode == "0"
        );
    }
}

#[tokio::test]
async fn another_application_finishes_its_download_while_the_package_handoff_waits() {
    let dir = tempfile::tempdir().unwrap();
    let s = super::sandbox::DebSandbox::new().unwrap();
    let mut h = TestInstallerHost::new(yezi_db::Database::open(dir.path().join("app.db")).unwrap());
    h.data_dir = Some(dir.path().into());
    h.deb = Some(std::sync::Arc::new(super::consent::Fixture::sandbox(
        s.root_path().into(),
    )));
    let h = std::sync::Arc::new(h);
    let a = HandoffProbe::new("126", true);
    let b = HandoffProbe::new("0", false);
    let payload = deb(dir.path(), "review-ide", "1.0", "all", "");
    let one = {
        let (h, a, p) = (h.clone(), a.clone(), payload.clone());
        tokio::spawn(async move {
            HANDOFF_PROBE
                .scope(a, run(&h, InstallMode::Install, p, true))
                .await
        })
    };
    a.seen.notified().await;
    let probe_lock = h.install_locks.try_acquire("test/probe").unwrap();
    assert!(probe_lock.lock_package("review-ide:all").is_err());
    drop(probe_lock);
    let two = {
        let (h, b) = (h.clone(), b.clone());
        tokio::spawn(async move {
            HANDOFF_PROBE
                .scope(
                    b,
                    run_for(
                        &h,
                        InstallMode::Install,
                        payload,
                        true,
                        "another/review-ide",
                    ),
                )
                .await
        })
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !h
            .downloads()
            .snapshot()
            .iter()
            .any(|t| t.task_id == "another/review-ide" && t.state == DownloadState::Installing)
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("second HTTP transfer did not complete");
    assert!(
        b.fd.lock().unwrap().is_none(),
        "the second package handoff ran during the first"
    );
    assert!(h
        .downloads()
        .snapshot()
        .iter()
        .any(|t| t.task_id == APP && t.state == DownloadState::Installing));
    a.release.notify_one();
    assert!(one.await.unwrap().unwrap_err().is_cancelled());
    assert!(two.await.unwrap().is_ok());
    a.closed();
    b.closed();
}
