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
            msi_code: None,
        }
    }
    fn evidence(&self, path: &Path) -> Option<ProgramEvidence> {
        Some(ProgramEvidence {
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
pub(in crate::installer) fn rpm_archive_evidence(path: &Path) -> Option<ExpectedProduct> {
    Some(archive(&database().ok()?, path)?.expected())
}
pub(in crate::installer) fn rpm_owner_evidence(path: &Path) -> Option<ProgramEvidence> {
    let r = query(
        &database().ok()?,
        &["-qf", "--qf", FORMAT, "--", path.to_str()?],
    )
    .ok()?;
    RpmIdentity::from_query(r.code, &r.stdout)?.evidence(path)
}
pub(in crate::installer) fn rpm_candidates(expected: &ExpectedProduct) -> Option<Vec<PathBuf>> {
    if expected.publisher != SOURCE
        || !expected
            .product
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-+".contains(&c))
        || expected.product.starts_with('-')
    {
        return None;
    }
    let db = database().ok()?;
    let output = query(&db, &["-q", "--qf", FORMAT, "--", &expected.product]).ok()?;
    if output.code == Some(1)
        && output.stderr.trim().is_empty()
        && output.stdout.trim() == format!("package {} is not installed", expected.product)
    {
        return Some(vec![]);
    }
    let observed = RpmIdentity::from_query(output.code, &output.stdout)?;
    if observed.label() != expected.product {
        return None;
    }
    let files = query(&db, &["-ql", "--", &expected.product]).ok()?;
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
        let m = std::fs::symlink_metadata(path).ok()?;
        if m.is_file() && m.permissions().mode() & 0o111 != 0 {
            paths.push(path.to_owned());
        }
    }
    Some(paths)
}
