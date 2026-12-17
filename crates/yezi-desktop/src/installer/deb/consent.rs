use crate::installer::{
    leftovers::Outcome, managed, InstallEngine, InstallerHost, TestInstallerHost,
};
use yezi_model::models::InstalledApp;

fn imported() -> (tempfile::TempDir, TestInstallerHost, InstalledApp) {
    let dir = tempfile::tempdir().unwrap();
    let db = yezi_db::Database::open(dir.path().join("db")).unwrap();
    let app: InstalledApp = serde_json::from_value(serde_json::json!({
        "app_id":"mock/fixture","app_name":"Fixture","install_path":"/usr/bin/yezi-047-fixture",
        "version":"1","installed_at":100,"install_method":"system_import",
        "install_scope":"system_installer","asset_name":"","asset_sha256":"",
        "uninstall_command":"NEVER_EXECUTE"
    }))
    .unwrap();
    managed::record_installed(&db, &app).unwrap();
    let mut state = TestInstallerHost::new(db);
    state.deb = Some(Default::default());
    (dir, state, app)
}

#[tokio::test]
async fn imported_command_cannot_override_the_package_or_reuse_a_confirmation() {
    let (_dir, state, app) = imported();
    let invoke =
        |token, purge| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, purge);
    let Outcome::Confirm {
        token,
        package: Some(label),
        ..
    } = invoke(None, false).await.unwrap()
    else {
        panic!()
    };
    assert!(label.starts_with("fixture:amd64 1.0"));
    assert!(label.contains("Fixture Editor"));
    assert!(invoke(Some(token.clone()), true).await.is_err());
    assert!(invoke(Some(token), false).await.is_err());
    assert!(state
        .db()
        .unwrap()
        .get_installed_app(&app.app_id)
        .unwrap()
        .is_some());
}

use super::{policy::*, Host, System};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Barrier, Mutex,
};

#[derive(Default)]
pub struct Fixture {
    pub(super) sandbox: Option<std::path::PathBuf>,
    applied: Mutex<Option<bool>>,
    calls: AtomicUsize,
    postchecks: AtomicUsize,
    fault: Mutex<&'static str>,
    gate: Mutex<Option<Arc<Barrier>>>,
}
impl Fixture {
    pub(super) fn sandbox(root: std::path::PathBuf) -> Self {
        Self {
            sandbox: Some(root),
            ..Default::default()
        }
    }
}
impl Host for Fixture {
    fn root(&self) -> &std::path::Path {
        self.sandbox.as_deref().unwrap_or(std::path::Path::new("/"))
    }

    fn authorize(&self, args: &[String]) -> Result<i32, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(b) = self.gate.lock().unwrap().as_ref() {
            b.wait();
            b.wait();
        }
        let mut args = args.to_vec();
        match *self.fault.lock().unwrap() {
            "cancel" => return Ok(126),
            "denied" => return Ok(127),
            "busy" => return Ok(BUSY),
            "expire" => args[5] = "0".into(),
            "extra" => args.push("--force".into()),
            "action" => args[0] = "install".into(),
            "path" => args[3] = "/tmp/not-accepted".into(),
            _ => (),
        }
        let result = super::transaction::perform(self, &args, |pkg, purge| {
            let fault = *self.fault.lock().unwrap();
            if fault == "not started" {
                return Err(NOT_STARTED);
            }
            if let Some(root) = &self.sandbox {
                assert_eq!(pkg, "review-ide:all");
                return super::lifecycle_tests::sandbox_dpkg(root)
                    .args([if purge { "--purge" } else { "--remove" }, "--", pkg])
                    .status()
                    .map(|s| s.success())
                    .map_err(|_| NOT_STARTED);
            }
            assert_eq!(pkg, "fixture:amd64");
            let old = self.applied.lock().unwrap().replace(purge);
            assert!(old.is_none());
            if fault == "legacy failure" {
                return Err(LEGACY_FAILED);
            }
            Ok(!matches!(
                fault,
                "changed nonzero" | "partial nonzero" | "query error after nonzero"
            ))
        });
        Ok(result.err().unwrap_or(0))
    }
}
const EXE: &str = "/usr/bin/yezi-047-fixture";
const DESKTOP: &str = "/usr/share/applications/fixture.desktop";
const SECOND: &str = "/usr/share/applications/editor.desktop";
impl System for Fixture {
    fn configuration(&self) -> Result<String, String> {
        Ok(match *self.fault.lock().unwrap() {
            "force" => "force-depends",
            "hook" => "pre-invoke=external",
            "redirect" => "admindir=/tmp/other",
            _ => "no-debsig\nlog /var/log/dpkg.log",
        }
        .into())
    }
    fn query(&self, tool: &str, args: &[&str]) -> Result<String, String> {
        if let Some(root) = &self.sandbox {
            let mut cmd = super::system::command(tool);
            match tool {
                QUERY => {
                    cmd.arg(format!("--admindir={}/var/lib/dpkg", root.display()))
                        .args(args);
                }
                DPKG => {
                    assert!(matches!(
                        args,
                        ["--print-architecture"] | ["--print-foreign-architectures"]
                    ));
                    cmd.args(args);
                }
                APT => {
                    assert!(args.starts_with(&["-s", "-qq"]));
                    if !std::path::Path::new(APT).is_file() {
                        let version =
                            self.query(QUERY, &["-W", "-f=${Version}", "--", "review-ide"])?;
                        return Ok(format!("Remv review-ide [{version}]\n"));
                    }
                    let root = root.display();
                    for key in ["Dir::State", "Dir::Cache", "Dir::Log"] {
                        cmd.args(["-o", &format!("{key}={root}")]);
                    }
                    cmd.args([
                        "-o",
                        "Dir::Etc::sourcelist=/dev/null",
                        "-o",
                        &format!("Dir::Etc::sourceparts={root}/empty"),
                    ]);
                    for arg in args {
                        cmd.arg(arg.replace(
                            "Dir::State::status=/var/lib/dpkg/status",
                            &format!("Dir::State::status={root}/var/lib/dpkg/status"),
                        ));
                    }
                }
                _ => panic!("unexpected tool {tool}"),
            }
            let output = cmd
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .output()
                .unwrap();
            return if output.status.success() {
                Ok(String::from_utf8(output.stdout).unwrap())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).into_owned())
            };
        }
        let fault = *self.fault.lock().unwrap();
        let arch = match fault {
            "foreign" | "ambiguous" => "i386",
            "all" => "all",
            _ => "amd64",
        };
        Ok(match (tool, args) {
            (QUERY, ["-S", "--", EXE]) => match fault {
                "diverted" => format!("diversion by other from: {EXE}\nfixture: {EXE}\n"),
                "multiple" => format!("fixture, other: {EXE}\n"),
                "option" => format!("-x: {EXE}\n"),
                "glob" => format!("fix*: {EXE}\n"),
                "wrong file" => "fixture: /usr/bin/other\n".into(),
                "no dpkg" => return Err(MANUAL.into()),
                _ => format!("fixture: {EXE}\n"),
            },
            (QUERY, ["-S", "--", DESKTOP]) if fault == "entry owner" => {
                format!("other: {DESKTOP}\n")
            }
            (QUERY, ["-S", "--", file]) => format!("fixture: {file}\n"),
            (QUERY, ["-L", "--", _]) => {
                let exe = if fault.starts_with("/opt/yezi-047-fixture/") {
                    fault
                } else {
                    EXE
                };
                format!("{exe}\n{DESKTOP}\n{SECOND}\n")
            }
            (QUERY, ["-W", fields, "--", "fixture"]) if fields.contains("Status-Status") => {
                format!("fixture|{arch}|1.0|installed")
            }
            (QUERY, ["-W", _, "--", "fixture"]) => {
                let status = match fault {
                    "essential" => "install ok installed|yes||optional|",
                    "protected" => "install ok installed||yes|optional|",
                    "priority" => "install ok installed|||required|",
                    "partial" => "install ok half-installed|||optional|",
                    "provider" => "install ok installed|||optional|virtual-fixture",
                    _ => "install ok installed|||optional|",
                };
                if fault == "virtual" {
                    "real-name|amd64|1.0|install ok installed|||optional|".into()
                } else {
                    format!("fixture|{arch}|1.0|{status}")
                }
            }
            (QUERY, ["-W", POST]) => {
                self.postchecks.fetch_add(1, Ordering::SeqCst);
                let expected = "dpkg\tamd64\tinstall ok installed\n";
                match fault {
                    "post error" | "query error after nonzero" => return Err("query failed".into()),
                    "empty" => return Ok(String::new()),
                    "truncated" => return Ok(format!("{expected}fixture\tamd64")),
                    "residue" => {
                        return Ok(format!(
                            "{expected}fixture\tamd64\tdeinstall ok config-files\n"
                        ))
                    }
                    "partial nonzero" => {
                        return Ok(format!(
                            "{expected}fixture\tamd64\tdeinstall ok half-installed\n"
                        ))
                    }
                    "installed" => {
                        return Ok(format!("{expected}fixture\tamd64\tinstall ok installed\n"))
                    }
                    _ => (),
                }
                match *self.applied.lock().unwrap() {
                    Some(true) => expected.into(),
                    Some(false) => format!("{expected}fixture\tamd64\tdeinstall ok config-files\n"),
                    None => panic!("postcondition before execution"),
                }
            }
            (QUERY, ["-W", _]) => {
                let deps = match fault {
                    "dependency" => "other\tamd64\tinstalled\tfixture:any (>= 1)\t\n",
                    "provider" => "other\tamd64\tinstalled\t\tlibfoo | virtual-fixture\n",
                    _ => "",
                };
                format!("fixture\t{arch}\tinstalled\t\t\n{deps}")
            }
            (DPKG, ["--print-architecture"]) => "amd64\n".into(),
            (APT, ["-s", "-qq", .., "remove", "--", _]) => match fault {
                "foreign" => "Remv fixture:i386 [1.0]",
                "unknown" => "Remv fixture [1.0]\nUpgrade bar [2.0]",
                "missing" => "",
                "extra install" => "Inst other\nRemv fixture [1.0]",
                "extra remove" => "Remv fixture [1.0]\nRemv desktop",
                "extra configure" => "Remv fixture [1.0]\nConf other",
                "wrong version" => "Remv fixture [2.0]",
                "wrong action" => "Purg fixture [1.0]",
                "wrong arch" => "Remv fixture:arm64 [1.0]",
                "mixed" => "其他操作\nRemv fixture [1.0]",
                "timeout" => return Err("查询超时".into()),
                _ => "Remv fixture [1.0]\n",
            }
            .into(),
            (APT, ["-s", "-qq", .., "purge", "--", "fixture:amd64"]) => {
                "Purg fixture [1.0]\n".into()
            }
            _ => panic!("{tool} {args:?}"),
        })
    }
    fn stamp(&self, path: &str) -> Result<String, String> {
        match (*self.fault.lock().unwrap(), path) {
            ("reinstalled", EXE) => Ok("same version, new inode".into()),
            ("link", EXE) => Err(MANUAL.into()),
            ("new database", STATUS) => Ok("different system".into()),
            _ => Ok(path.to_string()),
        }
    }
    fn desktop(&self, path: &str) -> Result<String, String> {
        if let Some(root) = &self.sandbox {
            return std::fs::read_to_string(root.join(path.trim_start_matches('/')))
                .map_err(|e| e.to_string());
        }
        let name = if path == DESKTOP || *self.fault.lock().unwrap() == "ambiguous name" {
            "Fixture"
        } else {
            "Fixture Editor"
        };
        let exec = match *self.fault.lock().unwrap() {
            path if path.starts_with("/opt/yezi-047-fixture/") => path.to_string(),
            "ambiguous name" if path == SECOND => "other".into(),
            "wrapper" => format!("env {EXE}"),
            "argument" => format!("{EXE} /opt/other.jar"),
            "try" => format!("{EXE}\nTryExec=/usr/bin/other"),
            "duplicate" => format!("{EXE}\nExec=/usr/bin/other"),
            "activation" => format!("{EXE}\nDBusActivatable=true"),
            "alias" => format!("{EXE}\nTryExec=/usr/bin/java"),
            "malformed" => format!("{EXE} %U %f"),
            "missing" => "other".into(),
            _ => format!("{EXE} %u"),
        };
        Ok(format!(
            "[Desktop Entry]\nName={name}\nType=Application\nExec={exec}\n"
        ))
    }
}

#[tokio::test]
async fn remove_and_purge_complete_only_after_authorized_revalidation_and_postcheck() {
    for purge in [false, true] {
        let (_dir, state, app) = imported();
        let invoke = |token| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, purge);
        let Outcome::Confirm { token, .. } = invoke(None).await.unwrap() else {
            panic!()
        };
        assert!(matches!(
            invoke(Some(token)).await.unwrap(),
            Outcome::Done { .. }
        ));
        assert!(state
            .db()
            .unwrap()
            .get_installed_app(&app.app_id)
            .unwrap()
            .is_none());
    }
}

#[tokio::test]
async fn uncertain_owner_entry_state_or_plan_never_reaches_authorization() {
    let (_dir, state, app) = imported();
    let fixture = state.deb.as_ref().unwrap();
    for fault in [
        "multiple",
        "option",
        "glob",
        "wrong file",
        "diverted",
        "no dpkg",
        "entry owner",
        "link",
        "essential",
        "protected",
        "priority",
        "partial",
        "virtual",
        "provider",
        "dependency",
        "unknown",
        "missing",
        "extra install",
        "extra remove",
        "extra configure",
        "wrong version",
        "wrong action",
        "wrong arch",
        "ambiguous",
        "mixed",
        "timeout",
        "wrapper",
        "activation",
        "argument",
        "try",
        "duplicate",
        "alias",
        "malformed",
        "ambiguous name",
        "force",
        "hook",
        "redirect",
    ] {
        *fixture.fault.lock().unwrap() = fault;
        assert!(
            InstallEngine::uninstall_reviewed(&state, &app.app_id, None, false)
                .await
                .is_err(),
            "{fault}"
        );
    }
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
    assert!(fixture.applied.lock().unwrap().is_none());
}

#[tokio::test]
async fn qualified_foreign_and_all_architectures_have_distinct_labels() {
    let (_dir, state, app) = imported();
    for (fault, expected) in [("foreign", "fixture:i386"), ("all", "fixture:all")] {
        *state.deb.as_ref().unwrap().fault.lock().unwrap() = fault;
        let preview = InstallEngine::uninstall_reviewed(&state, &app.app_id, None, false)
            .await
            .unwrap();
        let Outcome::Confirm {
            package: Some(label),
            ..
        } = preview
        else {
            panic!()
        };
        assert!(label.starts_with(expected));
    }
}

#[tokio::test]
async fn paused_authorization_rechecks_identity_protection_dependencies_and_request() {
    for during in [
        "reinstalled",
        "new database",
        "redirect",
        "force",
        "protected",
        "dependency",
        "timeout",
        "expire",
        "extra",
        "action",
        "path",
    ] {
        let (_dir, state, app) = imported();
        let fixture = state.deb.as_ref().unwrap();
        let gate = Arc::new(Barrier::new(2));
        *fixture.gate.lock().unwrap() = Some(gate.clone());
        let invoke = |token| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, false);
        let Outcome::Confirm { token, .. } = invoke(None).await.unwrap() else {
            panic!()
        };
        let alter = fixture.clone();
        let change = std::thread::spawn(move || {
            gate.wait();
            *alter.fault.lock().unwrap() = during;
            gate.wait();
        });
        let err = invoke(Some(token)).await.unwrap_err();
        change.join().unwrap();
        assert!(err.to_string().contains("重新确认"), "{during}: {err}");
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        assert!(fixture.applied.lock().unwrap().is_none());
        assert!(state
            .db()
            .unwrap()
            .get_installed_app(&app.app_id)
            .unwrap()
            .is_some());
    }
}

#[tokio::test]
async fn cancellation_and_uncertain_results_retain_the_record_and_write_history() {
    for fault in [
        "cancel",
        "denied",
        "busy",
        "not started",
        "post error",
        "empty",
        "truncated",
        "residue",
        "installed",
    ] {
        let (_dir, state, app) = imported();
        let fixture = state.deb.as_ref().unwrap();
        *fixture.fault.lock().unwrap() = fault;
        let invoke = |token| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, true);
        let Outcome::Confirm { token, .. } = invoke(None).await.unwrap() else {
            panic!()
        };
        let result = invoke(Some(token)).await;
        let status = if fault == "cancel" {
            assert!(matches!(result, Ok(Outcome::Cancelled)));
            "cancelled"
        } else {
            if matches!(fault, "denied" | "busy" | "not started") {
                assert!(result.is_err(), "{fault}");
            } else {
                assert!(matches!(result, Ok(Outcome::NeedsReview { .. })), "{fault}");
            }
            "needs_review"
        };
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            fixture.applied.lock().unwrap().is_some(),
            !matches!(fault, "cancel" | "denied" | "busy" | "not started")
        );
        let db = state.db().unwrap();
        assert!(db.get_installed_app(&app.app_id).unwrap().is_some());
        let rows = db.uninstall_history().unwrap();
        assert_eq!(rows.len(), 1);
        let row: serde_json::Value = serde_json::from_str(&rows[0]).unwrap();
        assert_eq!(row["status"], status);
    }
}

#[tokio::test]
async fn mismatched_or_unreadable_receipts_cannot_fall_back_to_an_import() {
    let (_dir, state, mut app) = imported();
    let sys = state.deb.as_ref().unwrap();
    app.install_method = "deb".into();
    let receipt = super::install::Identity::parse("fixture|amd64|1.0")
        .unwrap()
        .attest(&**sys, &app.install_path)
        .unwrap();
    for bad in ["other|amd64|1.0", "fixture|i386|1.0", "fixture|amd64|1.1"] {
        assert!(super::install::Identity::parse(bad)
            .unwrap()
            .attest(&**sys, &app.install_path)
            .is_err());
    }
    {
        let db = state.db().unwrap();
        managed::record_installed(&db, &app).unwrap();
        managed::save_receipt(&db, &app, &receipt).unwrap();
    }
    let invoke = || InstallEngine::uninstall_reviewed(&state, &app.app_id, None, false);
    assert!(invoke().await.is_ok());
    *sys.fault.lock().unwrap() = "reinstalled";
    assert!(invoke().await.is_err());
    *sys.fault.lock().unwrap() = "";
    state
        .db()
        .unwrap()
        .exec_write(
            "UPDATE installer_evidence SET path='/usr/bin/same-name-other-owner'",
            [],
        )
        .unwrap();
    assert!(invoke().await.is_err());
    assert_eq!(sys.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn revoke_and_mode_switch_invalidate_the_previous_confirmation() {
    let (_dir, state, app) = imported();
    let invoke =
        |token, purge| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, purge);
    let Outcome::Confirm { token: old, .. } = invoke(None, false).await.unwrap() else {
        panic!()
    };
    let Outcome::Confirm { token, .. } = invoke(None, true).await.unwrap() else {
        panic!()
    };
    assert!(invoke(Some(old), false).await.is_err());
    assert!(crate::installer::leftovers::revoke(&state, &token));
    assert!(invoke(Some(token), true).await.is_err());
    assert_eq!(state.deb.as_ref().unwrap().calls.load(Ordering::SeqCst), 0);
}

#[test]
fn command_does_not_inherit_alternate_configuration_roots_or_language() {
    let cmd = super::system::command(QUERY);
    assert_eq!(cmd.get_current_dir(), Some(std::path::Path::new("/")));
    let env = cmd
        .get_envs()
        .map(|(key, value)| (key.to_str().unwrap(), value.unwrap().to_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(
        env,
        vec![
            ("HOME", "/nonexistent"),
            ("LC_ALL", "C"),
            ("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        ]
    );
}

#[tokio::test]
async fn imported_shared_hosts_and_unmanaged_launchers_are_never_package_owners() {
    let (_dir, state, mut app) = imported();
    let fixture = state.deb.as_ref().unwrap();
    app.uninstall_command = None;
    for path in [
        "/opt/yezi-047-fixture/wine64",
        "/opt/yezi-047-fixture/java",
        "/opt/yezi-047-fixture/python3.12",
        "/opt/yezi-047-fixture/electron29",
        "/opt/yezi-047-fixture/nodejs",
        "/opt/yezi-047-fixture/javaws",
        "/opt/yezi-047-fixture/wineserver",
        "/opt/yezi-047-fixture/env",
        "/opt/Fixture.AppImage",
        "/snap/bin/fixture",
        "/var/lib/flatpak/app/fixture",
        "/home/user/fixture",
    ] {
        *fixture.fault.lock().unwrap() = path;
        app.install_path = path.to_string();
        managed::record_installed(&state.db().unwrap(), &app).unwrap();
        assert!(
            InstallEngine::uninstall_reviewed(&state, &app.app_id, None, false)
                .await
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn failed_repreview_makes_old_consent_unusable() {
    let (_dir, state, app) = imported();
    let fixture = state.deb.as_ref().unwrap();
    let invoke =
        |token, purge| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, purge);
    let Outcome::Confirm { token, .. } = invoke(None, false).await.unwrap() else {
        panic!()
    };
    *fixture.fault.lock().unwrap() = "dependency";
    assert!(invoke(None, true).await.is_err());
    *fixture.fault.lock().unwrap() = "";
    assert!(invoke(Some(token), false).await.is_err());
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn dpkg_nonzero_after_a_change_reads_back_but_never_completes_or_retries() {
    for (fault, checks) in [
        ("changed nonzero", 2),
        ("partial nonzero", 2),
        ("query error after nonzero", 2),
        ("legacy failure", 1),
    ] {
        let (_dir, state, app) = imported();
        let fixture = state.deb.as_ref().unwrap();
        *fixture.fault.lock().unwrap() = fault;
        let invoke = |token| InstallEngine::uninstall_reviewed(&state, &app.app_id, token, true);
        let Outcome::Confirm { token, .. } = invoke(None).await.unwrap() else {
            panic!()
        };
        assert!(
            matches!(
                invoke(Some(token.clone())).await.unwrap(),
                Outcome::NeedsReview { .. }
            ),
            "{fault}"
        );
        assert_eq!(*fixture.applied.lock().unwrap(), Some(true), "{fault}");
        assert!(invoke(Some(token)).await.is_err(), "{fault}");
        assert_eq!(fixture.calls.load(Ordering::SeqCst), 1, "{fault}");
        assert_eq!(fixture.postchecks.load(Ordering::SeqCst), checks, "{fault}");
        let db = state.db().unwrap();
        assert!(db.get_installed_app(&app.app_id).unwrap().is_some());
        let rows = db.uninstall_history().unwrap();
        assert_eq!(rows.len(), 1);
        let detail: serde_json::Value = serde_json::from_str(&rows[0]).unwrap();
        assert_eq!(detail["status"], "needs_review");
    }
}
