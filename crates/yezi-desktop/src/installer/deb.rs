//! Package consent is bound by the shared review engine, not by a package-name ticket.
#![cfg(target_os = "linux")]
#[cfg(test)]
pub(super) mod consent;
mod policy;
mod system;
#[cfg(test)]
mod transaction;

use super::InstallerHost;
use policy::{identify, inspect, valid, Plan, System, MANUAL};
use std::sync::Arc;
use system::Native;
use yezi_model::models::InstalledApp;

pub(super) fn archive_identity(path: &std::path::Path) -> Result<String, String> {
    let file = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or("无效的 deb 路径")?;
    let field = |key| {
        Native
            .query("/usr/bin/dpkg-deb", &["-f", file, key])
            .map(|s| s.trim_end().to_string())
    };
    let (name, architecture, version) =
        (field("Package")?, field("Architecture")?, field("Version")?);
    if !valid(&format!("{name}:{architecture}"), &version) {
        return Err("无效的 deb 归档身份".into());
    }
    Ok(format!("{name}|{architecture}|{version}"))
}

pub(super) fn lock_archive(
    guard: &super::coordination::InstallLockGuard,
    archive: &str,
) -> Result<(), String> {
    let parts: Vec<_> = archive.split('|').collect();
    let [name, arch, version] = parts.as_slice() else {
        return Err(MANUAL.into());
    };
    let identity = format!("{name}:{arch}");
    if !valid(&identity, version) {
        return Err(MANUAL.into());
    }
    guard.lock_package(&identity)?;
    guard.invalidate()
}

#[cfg(test)]
#[test]
fn archive_and_remove_compete_across_application_ids() {
    let locks = super::InstallLockRegistry::new();
    let install = locks.try_acquire("first/product").unwrap();
    let remove = locks.try_acquire("second/product").unwrap();
    lock_archive(&install, "fixture|amd64|1.0").unwrap();
    assert!(remove.lock_package("fixture:amd64").is_err());
    drop(install);
    remove.lock_package("fixture:amd64").unwrap();
}

fn installed(sys: &dyn System, app: &InstalledApp, raw: &str) -> Result<String, String> {
    let p = identify(sys, &app.install_path)?;
    if p.receipt != raw {
        return Err("deb 归档与已安装软件包不匹配，请核对安装结果".into());
    }
    Ok(format!("{}|{}", p.receipt, p.file))
}

pub(super) fn attest(app: &InstalledApp, raw: &str) -> Result<String, String> {
    installed(&Native, app, raw)
}

trait Host: System {
    fn authorize(&self, args: &[String]) -> Result<i32, String>;
}
impl Host for Native {
    fn authorize(&self, args: &[String]) -> Result<i32, String> {
        const PKEXEC: &str = "/usr/bin/pkexec";
        let guard = match yezi_net::config::active_process_app_config().channel {
            yezi_model::ReleaseChannel::Stable => "/usr/libexec/yezi-deb-guard",
            yezi_model::ReleaseChannel::Preview => "/usr/libexec/yezi-deb-guard-preview",
        };
        system::trusted(PKEXEC, true).map_err(|_| "缺少可信 pkexec，请使用系统包管理器")?;
        let helper =
            system::trusted(guard, true).map_err(|_| "未安装可信卸载助手，请使用系统包管理器")?;
        use std::os::unix::fs::MetadataExt;
        if helper.mode() & 0o6000 != 0 {
            return Err(MANUAL.into());
        }
        let mut child = system::command(PKEXEC)
            .arg("--disable-internal-agent")
            .arg(guard)
            .args(args)
            .spawn()
            .map_err(|_| "无法启动系统授权")?;
        Ok(child
            .wait()
            .ok()
            .and_then(|status| status.code())
            .unwrap_or(policy::PARTIAL))
    }
}

fn authorized(
    sys: &dyn Host,
    plan: &Plan,
    path: &str,
    purge: bool,
) -> Result<Option<bool>, String> {
    use policy::*;
    let args = [
        if purge { "purge" } else { "remove" }.into(),
        plan.package.id.clone(),
        plan.package.version.clone(),
        hash(path),
        plan.proof.clone(),
        (now() + EXPIRY).to_string(),
    ];
    match sys.authorize(&args)? {
        0 => Ok(verify(sys, &plan.package.id, purge).ok().map(|_| true)),
        126 => Ok(Some(false)),
        127 => Err("系统未授予卸载权限".into()),
        STALE => Err("软件包已变化、无法复验或授权已过期，请重新确认".into()),
        BUSY => Err("无法锁定系统包管理器，请稍后重试".into()),
        NOT_STARTED => Err("无法启动 dpkg 卸载，请使用系统包管理器".into()),
        status => {
            // Older helpers could report failure after touching dpkg state. Also
            // check the live database if a helper exits unexpectedly, but never
            // infer success from the state alone after an unsuccessful exit.
            if !matches!(status, LEGACY_FAILED | PARTIAL) {
                log::warn!("unexpected deb guard exit status: {status}");
            }
            let _ = verify(sys, &plan.package.id, purge);
            Ok(None)
        }
    }
}

fn host(_state: &dyn InstallerHost) -> Result<Arc<dyn Host>, String> {
    #[cfg(test)]
    return _state
        .deb_fixture()
        .map(|sys| sys as Arc<dyn Host>)
        .ok_or_else(|| MANUAL.into());
    #[cfg(not(test))]
    Ok(Arc::new(Native))
}

async fn prepare(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
) -> crate::AppResult<Plan> {
    let path = app.install_path.trim_matches('"').to_owned();
    if super::plan::detect_external_pm(std::path::Path::new(&path), None).is_some() {
        return Err(MANUAL.into());
    }
    let receipt = {
        let db = state.db()?;
        super::managed::receipt(&db, app)
            .map_err(|_| "安装凭据已失配或不可读，请使用系统包管理器")?
    };
    let sys = host(state)?;
    let (plan, direct) = super::run_blocking(move || inspect(&*sys, &path, purge)).await??;
    let p = &plan.package;
    if let Some(proof) = &receipt {
        if proof != &p.receipt && proof != &format!("{}|{}", p.receipt, p.file) {
            return Err("安装凭据不匹配，请使用系统包管理器".into());
        }
    }
    if (receipt.is_none() || app.install_method.eq_ignore_ascii_case("system_import"))
        && direct
            .iter()
            .filter(|v| v.eq_ignore_ascii_case(&app.app_name))
            .count()
            != 1
    {
        return Err("无法通过桌面入口确认归属，请使用原包管理器或「取消纳管」".into());
    }
    Ok(plan)
}

pub(super) async fn preview(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
) -> crate::AppResult<(String, String)> {
    let plan = prepare(state, app, purge).await?;
    Ok((plan.label, plan.proof))
}
pub(super) async fn execute(
    state: &dyn InstallerHost,
    app: &InstalledApp,
    purge: bool,
    expected: &str,
) -> crate::AppResult<Option<bool>> {
    let plan = prepare(state, app, purge).await?;
    if expected != plan.proof {
        return Err("软件包或安装记录已改变，确认已失效".into());
    }
    let path = app.install_path.trim_matches('"').to_owned();
    let sys = host(state)?;
    Ok(super::run_blocking(move || authorized(&*sys, &plan, &path, purge)).await??)
}

/// Used for discovery hints only. The consent path always rechecks ownership.
pub(super) fn package_query(tool: &str, args: &[&str]) -> Option<String> {
    if cfg!(test) || !matches!(tool, policy::QUERY | "/usr/bin/rpm") {
        return None;
    }
    Native.query(tool, args).ok()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Ownership {
    Owned(String),
    Unowned,
    Unknown,
}

#[derive(Clone, Copy)]
pub(super) enum Manager {
    Deb,
    Rpm,
}

fn classify_ownership(
    manager: Manager,
    path: &str,
    result: Result<system::QueryOutput, String>,
) -> Ownership {
    use Ownership::*;
    let Ok(result) = result else { return Unknown };
    let stdout = result.stdout.strip_suffix('\n').unwrap_or(&result.stdout);
    let stderr = result.stderr.strip_suffix('\n').unwrap_or(&result.stderr);
    match (manager, result.code) {
        (Manager::Deb, Some(1))
            if stdout.is_empty()
                && stderr == format!("dpkg-query: no path found matching pattern {path}") =>
        {
            Unowned
        }
        (Manager::Rpm, Some(1))
            if {
                let absent = format!("file {path} is not owned by any package");
                (stdout == absent && stderr.is_empty()) || (stderr == absent && stdout.is_empty())
            } =>
        {
            Unowned
        }
        (Manager::Deb, Some(0)) if result.stderr.is_empty() => {
            let Some((owner, exact)) = stdout.split_once(": ") else {
                return Unknown;
            };
            let qualified = if owner.contains(':') {
                owner.to_owned()
            } else {
                format!("{owner}:all")
            };
            if exact == path && policy::valid(&qualified, "0") {
                Owned(owner.to_owned())
            } else {
                Unknown
            }
        }
        (Manager::Rpm, Some(0))
            if result.stderr.is_empty()
                && !stdout.is_empty()
                && stdout
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".+_~^-".contains(&b)) =>
        {
            Owned(stdout.to_owned())
        }
        _ => Unknown,
    }
}

fn stable_path(p: &str) -> bool {
    p.starts_with('/')
        && p.len() <= 4096
        && !p.chars().any(char::is_control)
        && !p.contains(['*', '?', '[', ']', '\\'])
        && !p.split('/').skip(1).any(|s| matches!(s, "" | "." | ".."))
}

fn ownership_paths(raw: &str, resolved: &str, mgr: Manager) -> Vec<String> {
    let mut paths = vec![raw.to_owned(), resolved.to_owned()];
    if let Manager::Deb = mgr {
        // On merged /usr, the database can still record a pre-merge path.
        for path in [raw, resolved] {
            for stem in ["bin", "sbin", "lib", "lib32", "lib64", "libx32"] {
                let short = format!("/{stem}/");
                let long = format!("/usr{short}");
                if let Some(tail) = path.strip_prefix(&short) {
                    paths.push(format!("{long}{tail}"));
                }
                if let Some(tail) = path.strip_prefix(&long) {
                    paths.push(format!("{short}{tail}"));
                }
            }
        }
    }
    paths.sort_unstable();
    paths.dedup();
    paths
}

fn combine_paths(paths: &[String], probe: impl Fn(&str) -> Ownership) -> Ownership {
    use Ownership::*;
    let mut found = None;
    for path in paths {
        match probe(path) {
            Unowned => (),
            Owned(owner) if found.as_ref().is_none_or(|previous| previous == &owner) => {
                found = Some(owner)
            }
            _ => return Unknown,
        }
    }
    found.map_or(Unowned, Owned)
}

pub(super) fn package_ownership(path: &str, mgr: Manager) -> Ownership {
    if cfg!(test) || !stable_path(path) {
        return Ownership::Unknown;
    }
    inspect_ownership(path, mgr).unwrap_or(Ownership::Unknown)
}

fn inspect_ownership(path: &str, mgr: Manager) -> Option<Ownership> {
    use std::os::unix::fs::MetadataExt;
    use std::{fs, io::ErrorKind, path::Path};
    use Ownership::*;
    fn absent(path: &str) -> bool {
        matches!(fs::symlink_metadata(path),Err(err) if err.kind()==ErrorKind::NotFound)
    }
    fn database_stamp(path: &str) -> Option<(u64, u64, i64, i64, u64)> {
        let m = system::trusted(path, false).ok()?;
        (m.len() > 0).then(|| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec(), m.len()))
    }
    // A manager with neither a system executable nor a known database is not
    // applicable. A partial/unreadable installation is not proof of absence.
    let (tool, db_root, db_file) = match mgr {
        Manager::Deb => {
            if absent(policy::QUERY) && absent("/var/lib/dpkg") {
                return Some(Unowned);
            }
            (
                policy::QUERY,
                "/var/lib/dpkg".to_owned(),
                policy::STATUS.to_owned(),
            )
        }
        Manager::Rpm => {
            const ROOTS: [&str; 2] = ["/usr/lib/sysimage/rpm", "/var/lib/rpm"];
            const RPM: &str = "/usr/bin/rpm";
            if absent(RPM) && ROOTS.iter().all(|p| absent(p)) {
                return Some(Unowned);
            }
            let mut roots = ROOTS
                .iter()
                .filter(|p| !absent(p))
                .map(fs::canonicalize)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            roots.sort();
            roots.dedup();
            let [root] = roots.as_slice() else {
                return None;
            };
            if !ROOTS.contains(&root.to_str()?) {
                return None;
            }
            // If RPM is configured to use an alternate database, a negative
            // result from a stale default database cannot authorize removal.
            let configured = system::query_output(RPM, &["--eval", "%{_dbpath}"]).ok()?;
            let default = configured.stdout.strip_suffix('\n')?;
            if configured.code != Some(0)
                || !configured.stderr.is_empty()
                || !ROOTS.contains(&default)
                || fs::canonicalize(default).ok()?.as_path() != root
            {
                return None;
            }
            let mut databases = ["rpmdb.sqlite", "Packages", "Packages.db"]
                .into_iter()
                .map(|name| root.join(name))
                .filter(|p| !absent(p.to_str().unwrap_or("")))
                .collect::<Vec<_>>();
            if databases.len() != 1 {
                return None;
            }
            (
                RPM,
                root.to_str()?.to_owned(),
                databases.pop()?.into_os_string().into_string().ok()?,
            )
        }
    };
    let resolved = fs::canonicalize(path).ok()?;
    let resolved = resolved.to_str()?;
    if !stable_path(resolved) {
        return None;
    }
    let paths = ownership_paths(path, resolved, mgr);
    let before = database_stamp(&db_file)?;
    let owned = combine_paths(&paths, |candidate| {
        let result = match mgr {
            Manager::Deb => system::query_output(tool, &["-S", "--", candidate]),
            Manager::Rpm => system::query_output(
                tool,
                &[
                    "--root",
                    "/",
                    "--dbpath",
                    &db_root,
                    "-qf",
                    "--qf",
                    "%{VERSION}\n",
                    "--",
                    candidate,
                ],
            ),
        };
        classify_ownership(mgr, candidate, result)
    });
    (database_stamp(&db_file)? == before
        && fs::canonicalize(path).ok()?.as_path() == Path::new(resolved))
    .then_some(owned)
}

pub(super) fn install_status(_argv: &[String]) -> Result<std::process::ExitStatus, String> {
    // A user-owned path cannot prove that dpkg will reopen the SHA-verified
    // archive after elevation. Keep the verified asset but require installation
    // through the system package manager until a protected handoff is available.
    Err("无法在授权后锁定已核验的 deb 文件，请使用系统包管理器安装".into())
}

#[cfg(test)]
mod ownership_tests {
    use super::{
        classify_ownership, combine_paths, ownership_paths, system::QueryOutput, Manager,
        Ownership::*,
    };

    #[test]
    fn only_exact_no_owner_replies_count_as_negative_searches() {
        let path = "/opt/yezi-test/program";
        let inspect = |mgr, code, stdout: &str, stderr: &str| {
            classify_ownership(
                mgr,
                path,
                Ok(QueryOutput {
                    code,
                    stdout: stdout.to_owned(),
                    stderr: stderr.to_owned(),
                }),
            )
        };
        let deb_absent = "dpkg-query: no path found matching pattern /opt/yezi-test/program\n";
        assert_eq!(inspect(Manager::Deb, Some(1), "", deb_absent), Unowned);
        assert_eq!(
            inspect(
                Manager::Rpm,
                Some(1),
                "file /opt/yezi-test/program is not owned by any package\n",
                ""
            ),
            Unowned
        );
        assert_eq!(
            inspect(
                Manager::Deb,
                Some(0),
                "demo:amd64: /opt/yezi-test/program\n",
                ""
            ),
            Owned("demo:amd64".into())
        );
        for (mgr, code, stdout, stderr) in [
            (Manager::Deb, Some(0), "", ""),
            (Manager::Deb, Some(2), "", deb_absent),
            (Manager::Deb, None, "", deb_absent),
            (
                Manager::Deb,
                Some(1),
                "",
                "dpkg-query: failed to open package info file",
            ),
            (
                Manager::Deb,
                Some(1),
                "",
                "dpkg-query: no path found matching pattern /different",
            ),
            (
                Manager::Deb,
                Some(1),
                "demo: /opt/yezi-test/program\n",
                deb_absent,
            ),
            (
                Manager::Deb,
                Some(0),
                "demo, other: /opt/yezi-test/program\n",
                "",
            ),
            (
                Manager::Deb,
                Some(0),
                "demo: /opt/yezi-test/program\n",
                "warning",
            ),
            (
                Manager::Rpm,
                Some(1),
                "",
                "error: cannot open Packages database",
            ),
            (
                Manager::Rpm,
                Some(1),
                "file /other is not owned by any package",
                "",
            ),
            (Manager::Rpm, Some(0), "1.0\n2.0\n", ""),
        ] {
            assert_eq!(inspect(mgr, code, stdout, stderr), Unknown);
        }
        for error in [
            "tool missing",
            "permission denied",
            "timeout",
            "output limit",
        ] {
            assert_eq!(
                classify_ownership(Manager::Deb, path, Err(error.into())),
                Unknown
            );
        }
    }

    #[test]
    fn unresolved_alias_or_conflicting_owner_blocks_external_ownership() {
        let paths = ownership_paths("/opt/fixture/tool", "/usr/bin/tool", Manager::Deb);
        assert_eq!(paths, ["/bin/tool", "/opt/fixture/tool", "/usr/bin/tool"]);
        assert_eq!(combine_paths(&paths, |_| Unowned), Unowned);
        assert_eq!(
            combine_paths(&paths, |p| if p == "/bin/tool" {
                Owned("before-merge".into())
            } else {
                Unowned
            }),
            Owned("before-merge".into())
        );
        assert_eq!(
            combine_paths(&paths, |p| if p == "/bin/tool" { Unknown } else { Unowned }),
            Unknown
        );
        assert_eq!(combine_paths(&paths, |p| Owned(p.into())), Unknown);
    }
}
