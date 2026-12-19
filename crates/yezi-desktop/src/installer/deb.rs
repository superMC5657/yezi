//! Package consent is bound by the shared review engine, not by a package-name ticket.
#![cfg(target_os = "linux")]
#[cfg(test)]
pub(super) mod consent;
mod entry;
mod install;
pub use install::import_evidence;
pub use journal::{prepare_entry_selection, scanner_choices};
pub(super) mod inventory;
mod journal;
pub(in crate::installer) use journal::stop_known_blocked_repair;
pub(super) use journal::{reconcile as reconcile_install, Target};
#[cfg(test)]
mod lifecycle_tests;
pub(super) use install::{
    deploy, guard_legacy_import, guard_legacy_import_async, launch, Identity,
};
mod policy;
#[cfg(any(test, feature = "deb-fixture"))]
pub(super) mod sandbox;
mod software_center;
pub(super) mod system;
#[cfg(any(test, feature = "deb-fixture"))]
mod transaction;

use super::InstallerHost;
use policy::{inspect, Plan, System, MANUAL};
use std::{
    fs::File,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::Arc,
};
use system::Native;
use yezi_model::models::InstalledApp;

/// Keep the descriptor open until dpkg exits. Both metadata inspection and the
/// privileged installer reopen the same immutable file, even across a long prompt.
pub(super) struct Archive {
    _file: File,
    pub path: PathBuf,
    pub identity: Identity,
}

// memfd storage is backed by shmem. Refuse only when the archive itself
// exceeds reported available memory plus swap. Missing statistics are not a veto.
fn available_shmem(info: &str) -> Option<u64> {
    let kib = |name: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(name))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()
    };
    kib("MemAvailable:")?
        .checked_add(kib("SwapFree:")?)?
        .checked_mul(1024)
}

// A hard cgroup-v2 ceiling is useful only when both memory and swap
// are finite. Do not subtract current use (it may include reclaimable cache).
fn cgroup_ceiling(root: &Path, membership: &str) -> Option<u64> {
    let group = membership.lines().find_map(|l| l.strip_prefix("0::/"))?;
    let rel = Path::new(group);
    if rel
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let leaf = root.join(rel);
    leaf.ancestors()
        .take_while(|p| p.starts_with(root))
        .filter_map(|p| {
            let read = |k| {
                std::fs::read_to_string(p.join(k))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            read("memory.max")?.checked_add(read("memory.swap.max")?)
        })
        .min()
}

#[test]
fn cgroup_upper_bound_needs_two_finite_limits() {
    let dir = tempfile::tempdir().unwrap();
    let child = dir.path().join("child");
    std::fs::create_dir(&child).unwrap();
    std::fs::write(child.join("memory.max"), "4096").unwrap();
    std::fs::write(child.join("memory.swap.max"), "max").unwrap();
    assert_eq!(cgroup_ceiling(dir.path(), "0::/child"), None);
    std::fs::write(dir.path().join("memory.max"), "4000").unwrap();
    std::fs::write(dir.path().join("memory.swap.max"), "800").unwrap();
    assert_eq!(cgroup_ceiling(dir.path(), "0::/child"), Some(4800));
    assert_eq!(cgroup_ceiling(dir.path(), "0::/../"), None);
}

#[test]
fn memory_estimate_includes_swap_and_requires_both_fields() {
    assert_eq!(
        available_shmem("MemAvailable: 8 kB\nSwapFree: 4 kB\n"),
        Some(12 * 1024)
    );
    assert_eq!(available_shmem("MemAvailable: 8 kB\n"), None);
}

fn create_archive_fd<T>(
    mut create: impl FnMut(rustix::fs::MemfdFlags) -> rustix::io::Result<T>,
) -> rustix::io::Result<T> {
    use rustix::fs::MemfdFlags;
    let flags = MemfdFlags::ALLOW_SEALING | MemfdFlags::CLOEXEC;
    create(flags | MemfdFlags::NOEXEC_SEAL).or_else(|e| match e {
        rustix::io::Errno::INVAL => create(flags),
        _ => Err(e),
    })
}
fn ensure_capacity(
    len: u64,
    hard_limit: Option<u64>,
    available: Option<u64>,
) -> crate::AppResult<()> {
    if hard_limit.is_some_and(|n| len > n) || available.is_some_and(|n| len > n) {
        Err("可用内存和交换空间不足以封存安装包，请释放内存后重试".into())
    } else {
        Ok(())
    }
}
#[test]
fn memfd_compatibility_only_retries_einval_and_memory_preflight_is_non_destructive() {
    use rustix::{fs::MemfdFlags, io::Errno};
    let mut seen = Vec::new();
    create_archive_fd(|f| {
        seen.push(f);
        if f.contains(MemfdFlags::NOEXEC_SEAL) {
            Err(Errno::INVAL)
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].contains(MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING));
    assert!(!seen[1].contains(MemfdFlags::NOEXEC_SEAL));
    let mut calls = 0;
    assert_eq!(
        create_archive_fd::<()>(|_| {
            calls += 1;
            Err(Errno::NOMEM)
        }),
        Err(Errno::NOMEM)
    );
    assert_eq!(calls, 1);
    let tmp = tempfile::tempfile().unwrap();
    tmp.set_len(2u64 << 30).unwrap();
    assert!(ensure_capacity(tmp.metadata().unwrap().len(), Some(64 << 20), None).is_err());
    assert!(ensure_capacity(16 << 10, None, None).is_ok());
}

/// Keep a verified immutable snapshot alive through metadata inspection and
/// the interactive system handoff for either Debian or RPM packages.
pub(super) fn sealed_package(source: &Path, sha256: &str) -> crate::AppResult<(File, PathBuf)> {
    use rustix::fs::{fcntl_add_seals, memfd_create, SealFlags};
    use std::io::Read;

    let input = File::open(source)?;
    let len = input.metadata()?.len();
    let limit = std::fs::read_to_string("/proc/self/cgroup")
        .ok()
        .and_then(|s| cgroup_ceiling(Path::new("/sys/fs/cgroup"), &s));
    ensure_capacity(
        len,
        limit,
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| available_shmem(&s)),
    )?;
    let fd = create_archive_fd(|flags| memfd_create("yezi-package", flags))
        .map_err(|e| format!("无法创建软件包封存文件，请检查系统内存或内核支持：{e}"))?;
    let mut file = File::from(fd);
    std::io::copy(&mut input.take(len), &mut file)
        .map_err(|e| format!("无法封存软件包，请检查可用内存和交换空间：{e}"))?;
    fcntl_add_seals(
        &file,
        SealFlags::WRITE | SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL,
    )
    .map_err(std::io::Error::from)?;
    let path = PathBuf::from(format!(
        "/proc/{}/fd/{}",
        std::process::id(),
        file.as_raw_fd()
    ));
    let (_, digest) = super::downloader_progress::sha256_of_file_blocking(&path)?;
    if !digest.eq_ignore_ascii_case(sha256) {
        return Err("安装包与下载时的校验值不符，请重新下载".into());
    }
    Ok((file, path))
}
impl Archive {
    fn prepare(sys: &dyn Host, source: &Path, sha256: &str) -> crate::AppResult<Self> {
        let (file, path) = sealed_package(source, sha256)?;
        let identity = archive_identity(sys, &path)?;
        Ok(Self {
            _file: file,
            path,
            identity,
        })
    }
}

fn archive_identity(sys: &dyn Host, path: &Path) -> Result<Identity, String> {
    let file = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or("无效的 deb 路径")?;
    let field = |key| {
        let output = sys
            .output("/usr/bin/dpkg-deb", &["-f", file, key])
            .map_err(|_| "无法使用 dpkg-deb，请检查系统是否支持 deb 或选择其他格式")?;
        if output.code != Some(0) {
            return Err("无法读取 deb 安装包，请检查文件是否完整".to_owned());
        }
        Ok(output.stdout.trim_end().to_string())
    };
    let (name, architecture, version) =
        (field("Package")?, field("Architecture")?, field("Version")?);
    Identity::new(name, architecture, version)
}

#[cfg(test)]
#[test]
fn archive_and_remove_compete_across_application_ids() {
    let locks = super::InstallLockRegistry::new();
    let install = locks.try_acquire("first/product").unwrap();
    let remove = locks.try_acquire("second/product").unwrap();
    install.lock_package("fixture:amd64").unwrap();
    assert!(remove.lock_package("fixture:amd64").is_err());
    drop(install);
    remove.lock_package("fixture:amd64").unwrap();
}

trait Host: System {
    fn output(&self, tool: &str, args: &[&str]) -> Result<system::QueryOutput, String> {
        system::query_output(tool, args)
    }
    fn root(&self) -> &Path {
        Path::new("/")
    }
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
    #[cfg(feature = "deb-fixture")]
    if let Some(sys) = _state.deb_test_system().or_else(sandbox::active) {
        return Ok(sys);
    }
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
    if receipt.is_none() {
        guard_legacy_import_async(state, app).await?;
    }
    let sys = host(state)?;
    let (plan, direct) = super::run_blocking(move || {
        let path = install::logical_path(&*sys, &path)?;
        inspect(&*sys, &path, purge)
    })
    .await??;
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
    super::run_blocking(move || {
        let path = install::logical_path(&*sys, &path)?;
        authorized(&*sys, &plan, &path, purge)
    })
    .await?
    .map_err(Into::into)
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

pub(super) fn classify_ownership(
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

#[test]
fn changed_deb_is_rejected_before_reading_metadata() {
    let source = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(source.path(), b"replaced").unwrap();
    let err = Archive::prepare(&Native, source.path(), &policy::hash("downloaded"))
        .err()
        .unwrap();
    assert!(err.to_string().contains("校验值不符"));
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

#[test]
fn rpm_sealed_archive_survives_replacement_before_handoff() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("ordinary.rpm");
    std::fs::write(&source, b"first downloaded fixture").unwrap();
    let (_, digest) = super::downloader_progress::sha256_of_file_blocking(&source).unwrap();
    let (_hold, verified) = sealed_package(&source, &digest).unwrap();
    std::fs::write(&source, b"second fixture").unwrap();
    assert_eq!(
        std::fs::read(&verified).unwrap(),
        b"first downloaded fixture"
    );
    assert!(sealed_package(&source, &digest).is_err());
}
