//! pkgutil receipt ownership and bundle identifiers are evidence independent
//! of a display name, a coincidentally present .app, or open(1)'s exit status.
use std::path::{Path, PathBuf};
fn exact<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let mut rows = text
        .lines()
        .filter_map(|line| line.strip_prefix(key))
        .map(str::trim);
    let value = rows.next()?;
    (!value.is_empty() && rows.next().is_none()).then_some(value)
}
pub(super) fn pkg_id(id: &str) -> bool {
    id.len() <= 255
        && id.contains('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && id.as_bytes()[0].is_ascii_alphanumeric()
}
fn receipt_owner(
    file_report: &str,
    receipt: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let id = exact(file_report, "pkgid:")?;
    if !pkg_id(id) {
        return None;
    }
    let report = receipt(id)?;
    (exact(&report, "package-id:") == Some(id)
        && exact(&report, "version:").is_some()
        && exact(&report, "install-time:")?.parse::<u64>().ok()? > 0)
        .then(|| id.to_owned())
}
use crate::installer::external_identity::{ExpectedProduct, ProductIdentity, ProgramEvidence};
const SOURCE: &str = "system:pkgutil";
#[cfg(target_os = "macos")]
pub(in crate::installer) fn pkg_archive_evidence(path: &Path) -> Option<ExpectedProduct> {
    let (id, version) = super::pkg_archive::component(std::fs::File::open(path).ok()?)?;
    Some(ExpectedProduct {
        product: id,
        publisher: SOURCE.into(),
        msi_related: Vec::new(),
        msi_code: None,
        native_stamp: Some(version),
    })
}

#[cfg(target_os = "macos")]
fn query(args: &[&str]) -> Option<String> {
    use std::{io::Read, process::Stdio};
    let mut child = std::process::Command::new("/usr/sbin/pkgutil")
        .env("LC_ALL", "C")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut buf = Vec::new();
    let limit = 2 * 1024 * 1024;
    let read = child.stdout.take()?.take(limit + 1).read_to_end(&mut buf);
    if read.is_err() || buf.len() > limit as usize {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    if !child.wait().ok()?.success() {
        return None;
    }
    String::from_utf8(buf).ok()
}
fn file_receipt(
    path: &Path,
    query: impl Fn(&[&str]) -> Option<String>,
) -> Option<(String, String)> {
    let file = query(&["--file-info", path.to_str()?])?;
    let id = exact(&file, "pkgid:")?;
    if !pkg_id(id) {
        return None;
    }
    let report = query(&["--pkg-info", id])?;
    let ver = exact(&report, "version:")?.to_owned();
    Some((receipt_owner(&file, |_| Some(report))?, ver))
}

fn eligible_entry(path: &Path, apps: &[PathBuf]) -> Option<String> {
    use yezi_scanner::macos::{checked_bundle_program, read_info_plist};
    let folder = path.parent()?;
    if let Some(contents) = folder.parent().filter(|p| {
        p.file_name().is_some_and(|n| n == "Contents")
            && folder.file_name().is_some_and(|n| n == "MacOS")
    }) {
        let bundle = contents.parent()?;
        if !apps.iter().any(|root| bundle.parent() == Some(root)) {
            return None;
        }
        let meta = read_info_plist(&contents.join("Info.plist"))?;
        if checked_bundle_program(bundle, &meta)?.as_path() != path {
            return None;
        }
        let id = meta.identifier.filter(|id| pkg_id(id))?;
        return Some(format!("{}:{}", id, path.file_name()?.to_str()?));
    }
    if folder == Path::new("/usr/local/bin")
        || (path.starts_with("/opt") && folder.file_name().is_some_and(|n| n == "bin"))
    {
        return Some(path.to_str()?.to_owned());
    }
    None
}
fn file_entries(report: &str, files: &str, apps: &[PathBuf]) -> Option<Vec<PathBuf>> {
    use std::path::Component;
    if exact(report, "volume:")? != "/" {
        return None;
    }
    let loc = Path::new(exact(report, "location:")?);
    if loc
        .components()
        .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
    {
        return None;
    }
    let dest = Path::new("/").join(loc);
    let mut entries = Vec::new();
    for raw in files.lines() {
        let rel = Path::new(raw);
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| !matches!(c, Component::CurDir | Component::Normal(_)))
        {
            return None;
        }
        let p = dest.join(rel);
        if eligible_entry(&p, apps).is_none() {
            continue;
        }
        let meta = p.symlink_metadata().ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        if meta.is_file() {
            entries.push(p);
        }
    }
    entries.sort();
    entries.dedup();
    Some(entries)
}
#[cfg(target_os = "macos")]
fn roots() -> Vec<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = crate::installer::paths::user_home_dir() {
        roots.push(home.join("Applications"));
    }
    roots
}
#[cfg(target_os = "macos")]
pub(in crate::installer) fn pkg_candidates(wanted: &ExpectedProduct) -> Option<Vec<PathBuf>> {
    candidates_with(wanted, &roots(), query)
}
fn candidates_with(
    wanted: &ExpectedProduct,
    apps: &[PathBuf],
    query: impl Fn(&[&str]) -> Option<String>,
) -> Option<Vec<PathBuf>> {
    if wanted.publisher != SOURCE || !pkg_id(&wanted.product) {
        return None;
    }
    let ids = query(&["--pkgs"])?;
    if !ids.lines().any(|id| id == wanted.product) {
        return Some(Vec::new());
    }
    let info = query(&["--pkg-info", &wanted.product])?;
    if exact(&info, "package-id:")? != wanted.product {
        return None;
    }
    let files = query(&["--files", &wanted.product])?;
    file_entries(&info, &files, apps)
}
#[cfg(target_os = "macos")]
pub(in crate::installer) fn pkg_owner_evidence(path: &Path) -> Option<ProgramEvidence> {
    owner_with(path, &roots(), query)
}
fn owner_with(
    path: &Path,
    apps: &[PathBuf],
    query: impl Fn(&[&str]) -> Option<String>,
) -> Option<ProgramEvidence> {
    let comp = eligible_entry(path, apps)?;
    let (id, ver) = file_receipt(path, query)?;
    Some(ProgramEvidence {
        msi_registration: None,
        rpm_instance: None,
        identity: ProductIdentity {
            product: id,
            publisher: SOURCE.into(),
            component: comp,
        },
        version: Some(ver.clone()),
        native_stamp: Some(ver),
    })
}
#[cfg(unix)]
#[test]
fn pkg_file_list_is_relative_to_the_receipted_location_and_uses_the_declared_program() {
    let tmp = tempfile::tempdir().unwrap();
    let apps = tmp.path().join("Applications");
    let package = apps.join("Sample.app");
    let program = package.join("Contents/MacOS/Example");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::write(&program, b"ordinary executable fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::write(package.join("Contents/Info.plist"),b"<plist><dict><key>CFBundleExecutable</key><string>Example</string><key>CFBundleIdentifier</key><string>org.example.Sample</string></dict></plist>").unwrap();
    let info = format!("volume: /\nlocation: {}", tmp.path().display());
    let f="Applications/Sample.app/Contents/Info.plist\nApplications/Sample.app/Contents/MacOS/Example";
    let report =
        format!("package-id: org.example.package\nversion: 2.0\ninstall-time: 1234\n{info}");
    let expect = ExpectedProduct {
        product: "org.example.package".into(),
        publisher: SOURCE.into(),
        msi_related: Vec::new(),
        msi_code: None,
        native_stamp: Some("2.0".into()),
    };
    let query = |args: &[&str]| match args {
        ["--pkgs"] => Some("org.example.package".into()),
        ["--pkg-info", "org.example.package"] => Some(report.clone()),
        ["--files", "org.example.package"] => Some(f.into()),
        ["--file-info", _] => Some("pkgid: org.example.package".into()),
        _ => None,
    };
    let apps = vec![apps, tmp.path().join("user/Applications")];
    assert_eq!(
        candidates_with(&expect, &apps, query).unwrap(),
        vec![program.clone()]
    );
    let p = owner_with(&program, &apps, query).unwrap();
    assert!(expect.matches(&p.identity));
    assert_eq!(p.native_stamp, expect.native_stamp);
    assert!(
        candidates_with(&expect, &apps, |_| Some("org.other.package".into()))
            .unwrap()
            .is_empty()
    );
    for other in [
        "pkgid: org.wrong.package",
        "pkgid: org.example.package\npkgid: org.another.package",
    ] {
        assert!(owner_with(&program, &apps, |args| {
            if args.first() == Some(&"--file-info") {
                Some(other.into())
            } else {
                query(args)
            }
        })
        .is_none());
    }
    std::fs::create_dir_all(&apps[1]).unwrap();
    std::fs::rename(&package, apps[1].join("Sample.app")).unwrap();
    assert_eq!(
        file_entries(
            &format!("volume: /\nlocation: {}", tmp.path().join("user").display()),
            f,
            &apps
        )
        .unwrap(),
        vec![apps[1].join("Sample.app/Contents/MacOS/Example")]
    );
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn reopened_delayed_pkg_install_checks_the_current_owner_before_registering() {
    use crate::installer::{
        engine::{recheck_pending_external, ExternalEvidenceReader},
        external_check::{ExternalAsset, FreshBaseline, Receipt},
        InstallerHost, TestInstallerHost,
    };
    use std::{fs, os::unix::fs::PermissionsExt, sync::OnceLock};
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    fn query(args: &[&str]) -> Option<String> {
        let root = ROOT.get()?;
        match args {
            ["--pkgs"] => fs::read_to_string(root.join("ids")).ok(),
            ["--pkg-info", "org.example.fixture"] => fs::read_to_string(root.join("report")).ok(),
            ["--files", "org.example.fixture"] => {
                Some("Applications/Fixture.app/Contents/MacOS/Fixture".into())
            }
            ["--file-info", _] => fs::read_to_string(root.join("owner")).ok(),
            _ => None,
        }
    }
    fn apps() -> Vec<PathBuf> {
        vec![ROOT.get().unwrap().join("Applications")]
    }
    let scratch = yezi_net::test_support::private_tempdir();
    ROOT.set(scratch.path().canonicalize().unwrap()).unwrap();
    let root = ROOT.get().unwrap();
    let db = root.join("receipt.sqlite");
    let open = || TestInstallerHost::new(yezi_db::Database::open(&db).unwrap());
    let reader = ExternalEvidenceReader {
        installer: |_, _| panic!("offline check must not reopen a download"),
        candidates: |expected| candidates_with(expected, &apps(), query),
        program: |p| owner_with(p, &apps(), query),
    };
    let app_id = "sample/fixture";
    fs::write(root.join("ids"), "").unwrap();
    let expected = ExpectedProduct {
        product: "org.example.fixture".into(),
        publisher: SOURCE.into(),
        msi_code: None,
        msi_related: vec![],
        native_stamp: Some("2.1".into()),
    };
    let host = open();
    let rev = host.db().unwrap().installation_revision(app_id).unwrap();
    let entries = (reader.candidates)(&expected).unwrap();
    assert!(entries.is_empty());
    Receipt::prepare(
        &host,
        app_id,
        "Fixture",
        "v4",
        None,
        None,
        Some(FreshBaseline { expected, entries }),
        &"a".repeat(64),
        ExternalAsset {
            name: "Fixture.pkg".into(),
            method: "pkg".into(),
            verifies_download: true,
            attempt: None,
        },
        rev,
    )
    .unwrap();
    drop(host);
    let bundle = root.join("Applications/Fixture.app");
    let entry = bundle.join("Contents/MacOS/Fixture");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, b"ordinary fixture program bytes").unwrap();
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(bundle.join("Contents/Info.plist"),b"<plist><dict><key>CFBundleExecutable</key><string>Fixture</string><key>CFBundleIdentifier</key><string>org.example.FixtureApp</string></dict></plist>").unwrap();
    fs::write(root.join("ids"), "org.example.fixture").unwrap();
    fs::write(root.join("report"),format!("package-id: org.example.fixture\nversion: 2.1\ninstall-time: 2222\nvolume: /\nlocation: {}",root.display())).unwrap();
    fs::write(root.join("owner"), "pkgid: org.other.fixture").unwrap();
    let host = open();
    recheck_pending_external(&host, reader).await.unwrap();
    assert!(host
        .db()
        .unwrap()
        .get_installed_app(app_id)
        .unwrap()
        .is_none());
    drop(host);
    fs::write(root.join("owner"), "pkgid: org.example.fixture").unwrap();
    let host = open();
    recheck_pending_external(&host, reader).await.unwrap();
    drop(host);
    let host = open();
    let db = host.db().unwrap();
    let installed = db.get_managed_record(app_id).unwrap().unwrap();
    assert_eq!(installed.version, "2.1");
    assert_eq!(installed.install_path, entry.to_str().unwrap());
    assert_eq!(
        installed.install_scope,
        Some(yezi_model::models::InstallScope::SystemInstaller)
    );
    assert!(installed.uninstall_command.is_none());
    assert!(db.installation(app_id).unwrap().removal_grant.is_none());
    assert!(db.pending_external_installations().unwrap().is_empty());
}
