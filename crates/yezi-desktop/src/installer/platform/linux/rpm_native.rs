//! Bind the archive identity, exact installed ownership and the durable receipt.
use super::RpmIdentity;
use crate::installer::{
    deb::system::{self, QueryOutput},
    external_identity::{ExpectedProduct, ProductIdentity, ProgramEvidence},
};
use std::path::{Path, PathBuf};
pub(super) const RPM: &str = "/usr/bin/rpm";
pub(super) const FORMAT: &str = "%{NAME}\t%{EPOCHNUM}\t%{VERSION}\t%{RELEASE}\t%{ARCH}\n";
const SOURCE: &str = "system:rpmdb";
impl RpmIdentity {
    fn label(&self) -> String {
        format!("{}.{}", self.name, self.arch)
    }
    fn stamp(&self) -> String {
        format!("{}:{}-{}", self.epoch, self.version, self.release)
    }
    fn expected(&self) -> ExpectedProduct {
        ExpectedProduct {
            product: self.label(),
            publisher: SOURCE.into(),
            native_stamp: Some(self.stamp()),
            msi_related: Vec::new(),
            msi_code: None,
        }
    }
    fn evidence(&self, path: &Path, instance: String) -> Option<ProgramEvidence> {
        Some(ProgramEvidence {
            msi_registration: None,
            rpm_instance: Some(instance),
            identity: ProductIdentity {
                product: self.label(),
                publisher: SOURCE.into(),
                component: path.to_str()?.to_owned(),
            },
            version: Some(self.version.clone()),
            native_stamp: Some(self.stamp()),
        })
    }
}
pub(super) fn database() -> Result<PathBuf, String> {
    let out = system::query_output(RPM, &["--eval", "%{_dbpath}"])?;
    if out.code != Some(0) {
        return Err("无法读取 RPM 数据库位置".into());
    }
    let db = std::fs::canonicalize(out.stdout.trim()).map_err(|e| e.to_string())?;
    if !["/usr/lib/sysimage/rpm", "/var/lib/rpm"]
        .iter()
        .any(|p| db == Path::new(p))
    {
        return Err("无法确认系统 RPM 数据库".into());
    }
    Ok(db)
}
pub(super) fn query(db: &Path, args: &[&str]) -> Result<QueryOutput, String> {
    let mut argv = vec![
        "--root",
        "/",
        "--dbpath",
        db.to_str().ok_or("RPM 数据库路径无效")?,
    ];
    argv.extend_from_slice(args);
    system::query_output(RPM, &argv)
}
pub(super) fn archive(db: &Path, path: &Path) -> Option<RpmIdentity> {
    let r = query(db, &["-qp", "--qf", FORMAT, "--", path.to_str()?]).ok()?;
    RpmIdentity::from_query(r.code, &r.stdout)
}
/// rpm -U removes other compatible arches on some multilib configurations.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum InstallMode {
    Fresh,
    Upgrade,
}
impl InstallMode {
    pub(super) fn require_fresh_handoff(&self) -> Result<(), String> {
        match self {
            Self::Fresh => Ok(()),
            Self::Upgrade => Err(crate::installer::capabilities::RPM_SYSTEM_UPDATE.into()),
        }
    }

    #[cfg(feature = "deb-fixture")]
    pub(super) fn flag(&self) -> &'static str {
        match self {
            Self::Fresh => "-i",
            Self::Upgrade => "-U",
        }
    }
}
#[test]
fn only_fresh_installation_can_be_handed_to_a_separate_authorization_process() {
    assert!(InstallMode::Fresh.require_fresh_handoff().is_ok());
    assert!(InstallMode::Upgrade
        .require_fresh_handoff()
        .unwrap_err()
        .contains("系统包管理器更新"));
}

fn mode_with(
    path: &Path,
    id: &RpmIdentity,
    run: impl Fn(&[&str]) -> Option<QueryOutput>,
) -> Result<InstallMode, String> {
    let path = path.to_str().ok_or("RPM 路径无效")?;
    let obsolete = run(&["-qp", "--qf", "[%{OBSOLETENAME}\n]", "--", path])
        .ok_or("无法检查 RPM 的替换规则")?;
    if obsolete.code != Some(0) || !obsolete.stdout.is_empty() {
        return Err("此 RPM 声明替换其他软件包或无法确认替换范围，请在系统包管理器中审阅".into());
    }
    let existing =
        run(&["-q", "--qf", FORMAT, "--", &id.name]).ok_or("无法盘点已安装的同名 RPM 实例")?;
    if existing.code == Some(1)
        && existing.stderr.trim().is_empty()
        && existing.stdout.trim() == format!("package {} is not installed", id.name)
    {
        return Ok(InstallMode::Fresh);
    }
    if RpmIdentity::from_query(existing.code, &existing.stdout)
        .is_some_and(|old| old.name == id.name && old.arch == id.arch)
    {
        return Ok(InstallMode::Upgrade);
    }
    Err("当前 RPM 数据库中同名实例或架构不唯一匹配，系统升级可能移除另一实例；请到系统包管理器中审阅".into())
}
pub(super) fn install_mode(
    db: &Path,
    path: &Path,
    id: &RpmIdentity,
) -> Result<InstallMode, String> {
    mode_with(path, id, |args| query(db, args).ok())
}
pub(in crate::installer) fn rpm_archive_evidence(path: &Path) -> Option<ExpectedProduct> {
    Some(archive(&database().ok()?, path)?.expected())
}
pub(in crate::installer) fn rpm_owner_evidence(path: &Path) -> Option<ProgramEvidence> {
    let db = database().ok()?;
    owner_with(path, path, |args| query(&db, args).ok())
}
const INSTANCE_FORMAT: &str =
    "%{DBINSTANCE}\t%{INSTALLTID}\t%{NAME}\t%{EPOCHNUM}\t%{VERSION}\t%{RELEASE}\t%{ARCH}\n";

fn instance(r: QueryOutput) -> Option<(RpmIdentity, String)> {
    if !r.stderr.trim().is_empty() {
        return None;
    }
    let (id, rest) = r.stdout.split_once('\t')?;
    let (tid, row) = rest.split_once('\t')?;
    let id = id.parse::<std::num::NonZeroU32>().ok()?;
    let tid = tid.parse::<std::num::NonZeroU32>().ok()?;
    Some((RpmIdentity::from_query(r.code, row)?, format!("{id}:{tid}")))
}

fn owner_with(
    path: &Path,
    logical: &Path,
    run: impl Fn(&[&str]) -> Option<QueryOutput>,
) -> Option<ProgramEvidence> {
    let (id, stamp) = instance(run(&[
        "-qf",
        "--qf",
        INSTANCE_FORMAT,
        "--",
        logical.to_str()?,
    ])?)?;
    id.evidence(path, stamp)
}

#[derive(Debug)]
pub enum RpmInventory {
    Missing,
    Installed {
        stamp: String,
        instance: String,
        version: String,
        candidates: Vec<PathBuf>,
    },
}

pub(in crate::installer) fn rpm_candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
    Some(match rpm_inventory(expected)? {
        RpmInventory::Missing => vec![],
        RpmInventory::Installed { candidates, .. } => candidates,
    })
}

pub(in crate::installer) fn rpm_inventory(expected: &ExpectedProduct) -> Option<RpmInventory> {
    let db = database().ok()?;
    inventory_with(expected, Path::new("/"), |args| query(&db, args).ok())
}
fn inventory_with(
    expected: &ExpectedProduct,
    root: &Path,
    run: impl Fn(&[&str]) -> Option<QueryOutput>,
) -> Option<RpmInventory> {
    if expected.publisher != SOURCE
        || !expected
            .product
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
        || expected.product.starts_with('-')
    {
        return None;
    }
    let output = run(&["-q", "--qf", INSTANCE_FORMAT, "--", &expected.product])?;
    if output.code == Some(1)
        && output.stderr.trim().is_empty()
        && output.stdout.trim() == format!("package {} is not installed", expected.product)
    {
        return Some(RpmInventory::Missing);
    }
    let (observed, stamp) = instance(output)?;
    if observed.label() != expected.product {
        return None;
    }
    let files = run(&["-ql", "--", &expected.product])?;
    if files.code != Some(0) {
        return None;
    }
    use std::os::unix::fs::PermissionsExt;
    let mut paths = Vec::new();
    for raw in files.stdout.lines() {
        let path = Path::new(raw);
        if ![
            Path::new("/usr/bin"),
            Path::new("/usr/sbin"),
            Path::new("/usr/local/bin"),
        ]
        .contains(&path.parent().unwrap_or(Path::new("")))
            && !(path.starts_with("/opt")
                && path
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|n| n == "bin"))
        {
            continue;
        }
        if path.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::RootDir
            )
        }) {
            return None;
        }
        let path = root.join(path.strip_prefix("/").ok()?);
        let m = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        if m.is_file() && m.permissions().mode() & 0o111 != 0 {
            paths.push(path.to_owned());
        }
    }
    // The files query must belong to the same installed instance.
    let (current, again) = instance(run(&[
        "-q",
        "--qf",
        INSTANCE_FORMAT,
        "--",
        &expected.product,
    ])?)?;
    if observed != current || stamp != again {
        return None;
    }
    Some(RpmInventory::Installed {
        stamp: observed.stamp(),
        instance: stamp,
        version: observed.version,
        candidates: paths,
    })
}

// This adapter is compiled only with the dedicated Core test feature; it is
// selected explicitly by an integration test. No release environment override.
#[cfg(feature = "deb-fixture")]
pub mod fixture {
    use super::*;
    pub struct Probe<'a> {
        pub root: &'a Path,
        pub executable: &'a Path,
    }
    impl Probe<'_> {
        fn run(&self, args: &[&str]) -> Option<QueryOutput> {
            let out = std::process::Command::new(self.executable)
                .args(args)
                .output()
                .ok()?;
            Some(QueryOutput {
                code: out.status.code(),
                stdout: String::from_utf8(out.stdout).ok()?,
                stderr: String::from_utf8(out.stderr).ok()?,
            })
        }
        /// Read both real private package databases through the same ownership
        /// decision as imported applications. None represents a missing tool/db.
        pub fn routed_owner(
            &self,
            entry: &Path,
            dpkg_db: Option<&Path>,
            rpm_present: bool,
        ) -> Option<Option<crate::installer::AssetKind>> {
            use crate::installer::deb::{classify_ownership, Manager, Ownership};
            let logical = Path::new("/").join(entry.strip_prefix(self.root).ok()?);
            super::super::package_owner(
                logical.to_str()?,
                |path, mgr| {
                    let result = match mgr {
                        Manager::Deb => match dpkg_db {
                            None => return Ownership::Unowned,
                            Some(db) => std::process::Command::new("/usr/bin/dpkg-query")
                                .arg("--admindir")
                                .arg(db)
                                .args(["-S", "--", path])
                                .env("LC_ALL", "C")
                                .output()
                                .ok()
                                .and_then(|out| {
                                    Some(QueryOutput {
                                        code: out.status.code(),
                                        stdout: String::from_utf8(out.stdout).ok()?,
                                        stderr: String::from_utf8(out.stderr).ok()?,
                                    })
                                }),
                        },
                        Manager::Rpm if rpm_present => {
                            self.run(&["-qf", "--qf", "%{VERSION}\n", "--", path])
                        }
                        Manager::Rpm => return Ownership::Unowned,
                    };
                    classify_ownership(
                        mgr,
                        path,
                        result.ok_or_else(|| "fixture query failed".into()),
                    )
                },
                |_| None,
            )
            .map(|v| v.map(|(kind, _)| kind))
        }
        pub fn archive(&self, path: &Path) -> Option<ExpectedProduct> {
            let tmp = tempfile::NamedTempFile::new_in(self.root.parent()?).ok()?;
            std::fs::copy(path, tmp.path()).ok()?;
            let r = self.run(&["-qp", "--qf", FORMAT, "--", tmp.path().to_str()?])?;
            Some(RpmIdentity::from_query(r.code, &r.stdout)?.expected())
        }
        pub fn install_flag(&self, path: &Path) -> Result<&'static str, String> {
            let pathstr = path.to_str().ok_or("RPM fixture path")?;
            let r = self
                .run(&["-qp", "--qf", FORMAT, "--", pathstr])
                .ok_or("RPM fixture query")?;
            let id = RpmIdentity::from_query(r.code, &r.stdout).ok_or("RPM fixture identity")?;
            Ok(mode_with(path, &id, |args| self.run(args))?.flag())
        }
        pub fn candidates(&self, expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
            Some(match self.inventory(expected)? {
                RpmInventory::Missing => vec![],
                RpmInventory::Installed { candidates, .. } => candidates,
            })
        }
        pub fn inventory(&self, expected: &ExpectedProduct) -> Option<RpmInventory> {
            inventory_with(expected, self.root, |a| self.run(a))
        }
        pub fn owner(&self, path: &Path) -> Option<ProgramEvidence> {
            let logical = Path::new("/").join(path.strip_prefix(self.root).ok()?);
            owner_with(path, &logical, |a| self.run(a))
        }
    }
}
