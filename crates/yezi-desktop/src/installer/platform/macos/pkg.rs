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

fn eligible_entry(path: &Path, apps: &[PathBuf], fs_root: &Path) -> Option<String> {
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
    let relative = path.strip_prefix(fs_root).ok()?;
    let logical = Path::new("/").join(relative);
    let parent = logical.parent()?;
    if parent == Path::new("/usr/local/bin")
        || (logical.starts_with("/opt") && parent.file_name().is_some_and(|n| n == "bin"))
    {
        return Some(logical.to_str()?.to_owned());
    }
    None
}
fn file_entries(
    report: &str,
    files: &str,
    apps: &[PathBuf],
    fs_root: &Path,
) -> Option<Vec<PathBuf>> {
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
        if eligible_entry(&p, apps, fs_root).is_none() {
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
    candidates_with(wanted, &roots(), Path::new("/"), query)
}
fn candidates_with(
    wanted: &ExpectedProduct,
    apps: &[PathBuf],
    fs_root: &Path,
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
    file_entries(&info, &files, apps, fs_root)
}
#[cfg(target_os = "macos")]
pub(in crate::installer) fn pkg_owner_evidence(path: &Path) -> Option<ProgramEvidence> {
    owner_with(path, &roots(), Path::new("/"), query)
}
fn owner_with(
    path: &Path,
    apps: &[PathBuf],
    fs_root: &Path,
    query: impl Fn(&[&str]) -> Option<String>,
) -> Option<ProgramEvidence> {
    let comp = eligible_entry(path, apps, fs_root)?;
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
        candidates_with(&expect, &apps, Path::new("/"), query).unwrap(),
        vec![program.clone()]
    );
    let p = owner_with(&program, &apps, Path::new("/"), query).unwrap();
    assert!(expect.matches(&p.identity));
    assert_eq!(p.native_stamp, expect.native_stamp);
    assert!(candidates_with(&expect, &apps, Path::new("/"), |_| Some(
        "org.other.package".into()
    ))
    .unwrap()
    .is_empty());
    for other in [
        "pkgid: org.wrong.package",
        "pkgid: org.example.package\npkgid: org.another.package",
    ] {
        assert!(owner_with(&program, &apps, Path::new("/"), |args| {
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
            &apps,
            Path::new("/")
        )
        .unwrap(),
        vec![apps[1].join("Sample.app/Contents/MacOS/Example")]
    );
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn reopened_delayed_pkg_install_checks_the_current_owner_before_registering() {
    use crate::installer::{
        engine::{program_evidence, recheck_pending_external, ExternalEvidenceReader},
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
            ["--files", "org.example.fixture"] => fs::read_to_string(root.join("files")).ok(),
            ["--file-info", p] => {
                let owned = fs::read_to_string(root.join("files")).ok()?;
                if Path::new(p) == root.join(owned.trim()) {
                    fs::read_to_string(root.join("owner")).ok()
                } else {
                    Some("pkgid: org.other.same-name".into())
                }
            }
            _ => None,
        }
    }
    fn apps() -> Vec<PathBuf> {
        ["Applications", "home/Applications"]
            .into_iter()
            .map(|d| ROOT.get().unwrap().join(d))
            .collect()
    }
    let scratch = yezi_net::test_support::private_tempdir();
    ROOT.set(scratch.path().canonicalize().unwrap()).unwrap();
    let root = ROOT.get().unwrap();
    for (location, other, db_name) in [
        ("Applications", "home/Applications", "system.sqlite"),
        ("home/Applications", "Applications", "user.sqlite"),
    ] {
        let db = root.join(db_name);
        let open = || TestInstallerHost::new(yezi_db::Database::open(&db).unwrap());
        let reader = ExternalEvidenceReader {
            #[cfg(target_os = "linux")]
            rpm_inventory: |_| None,
            installer: |_, _| panic!("offline check must not reopen a download"),
            candidates: |expected| candidates_with(expected, &apps(), ROOT.get().unwrap(), query),
            program: |p| owner_with(p, &apps(), ROOT.get().unwrap(), query),
            located: |_, _| None,
            version: |_| None,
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
            false,
            None,
            None,
            Some(FreshBaseline { expected, entries }),
            &"a".repeat(64),
            ExternalAsset {
                name: "Fixture.pkg".into(),
                method: "pkg".into(),
                verifies_download: true,
                located_before: None,
                attempt: None,
            },
            rev,
        )
        .unwrap();
        drop(host);
        let add_app = |dir: &Path, bundle_id: &str| {
            let bundle = dir.join("Fixture.app");
            let entry = bundle.join("Contents/MacOS/Fixture");
            fs::create_dir_all(entry.parent().unwrap()).unwrap();
            fs::write(&entry, b"ordinary fixture program bytes").unwrap();
            fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
            fs::write(bundle.join("Contents/Info.plist"),format!("<plist><dict><key>CFBundleExecutable</key><string>Fixture</string><key>CFBundleIdentifier</key><string>{bundle_id}</string></dict></plist>")).unwrap();
            entry
        };
        let wrong = add_app(&root.join(other), "org.unrelated.FixtureApp");
        let entry = add_app(&root.join(location), "org.example.FixtureApp");
        fs::write(
            root.join("files"),
            format!("{location}/Fixture.app/Contents/MacOS/Fixture"),
        )
        .unwrap();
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
        let rev = {
            let db = host.db().unwrap();
            let installed = db.get_managed_record(app_id).unwrap().unwrap();
            assert_eq!(installed.version, "2.1");
            assert_eq!(Path::new(&installed.install_path), entry);
            db.installation_revision(app_id).unwrap()
        };
        let expected = ExpectedProduct {
            product: "org.example.fixture".into(),
            publisher: SOURCE.into(),
            msi_code: None,
            msi_related: vec![],
            native_stamp: Some("3.1".into()),
        };
        let prepare = |host: &TestInstallerHost| {
            Receipt::prepare(
                host,
                app_id,
                "Fixture",
                "v5",
                true,
                Some(&entry),
                program_evidence(&entry, reader),
                Some(FreshBaseline {
                    expected: expected.clone(),
                    entries: (reader.candidates)(&expected).unwrap(),
                }),
                &"b".repeat(64),
                ExternalAsset {
                    name: "Fixture-2.pkg".into(),
                    method: "pkg".into(),
                    verifies_download: true,
                    located_before: None,
                    attempt: Some(48),
                },
                rev,
            )
            .unwrap()
        };
        // Simulate only statuses the caller can prove *independently* of open(1).
        // For Installer.app itself, nonzero exit is deliberately still unknown.
        for err in [
            crate::AppError::AuthorizationCancelled,
            crate::AppError::invalid_input("拒绝授权"),
            crate::AppError::new("未能启动系统安装器"),
        ] {
            let (mut receipt, replay) = prepare(&host);
            assert!(!replay);
            receipt.returned(&host, &err).unwrap();
            assert!(host
                .db()
                .unwrap()
                .pending_external_installations()
                .unwrap()
                .is_empty());
            assert_eq!(
                host.db()
                    .unwrap()
                    .get_managed_record(app_id)
                    .unwrap()
                    .unwrap()
                    .version,
                "2.1"
            );
        }
        let (_, replay) = prepare(&host);
        assert!(!replay);
        drop(host);
        let write_stamp = |version: &str| {
            fs::write(root.join("report"),format!("package-id: org.example.fixture\nversion: {version}\ninstall-time: 2223\nvolume: /\nlocation: {}",root.display())).unwrap()
        };
        for mismatch in [false, true] {
            if mismatch {
                write_stamp("3.1");
                fs::write(root.join("owner"), "pkgid: org.unrelated").unwrap();
            }
            let host = open();
            recheck_pending_external(&host, reader).await.unwrap();
            assert_eq!(
                host.db()
                    .unwrap()
                    .get_managed_record(app_id)
                    .unwrap()
                    .unwrap()
                    .version,
                "2.1"
            );
            assert_eq!(
                host.db()
                    .unwrap()
                    .pending_external_installations()
                    .unwrap()
                    .len(),
                1
            );
        }
        fs::write(root.join("owner"), "pkgid: org.example.fixture").unwrap();
        {
            let host = open();
            recheck_pending_external(&host, reader).await.unwrap();
        }
        let host = open();
        assert_eq!(fs::read(wrong).unwrap(), b"ordinary fixture program bytes");
        let db = host.db().unwrap();
        let installed = db.get_managed_record(app_id).unwrap().unwrap();
        assert_eq!(installed.version, "3.1");
        assert_eq!(installed.install_path, entry.to_str().unwrap());
        assert_eq!(
            installed.install_scope,
            Some(yezi_model::models::InstallScope::SystemInstaller)
        );
        assert!(installed.uninstall_command.is_none());
        assert!(db.installation(app_id).unwrap().removal_grant.is_none());
        assert!(db.pending_external_installations().unwrap().is_empty());
    }
}

#[cfg(all(test, unix))]
#[tokio::test]
async fn cli_pkg_recheck_requires_changed_exact_receipt_and_preserves_system_ownership() {
    use crate::installer::{
        engine::{program_evidence, recheck_pending_external, ExternalEvidenceReader},
        external_check::{ExternalAsset, FreshBaseline, Receipt},
        InstallerHost, TestInstallerHost,
    };
    use std::{fs, os::unix::fs::PermissionsExt, sync::OnceLock};
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    fn query(args: &[&str]) -> Option<String> {
        let root = ROOT.get()?;
        match args {
            ["--pkgs"] => fs::read_to_string(root.join("ids")).ok(),
            ["--pkg-info", "org.example.cli"] => fs::read_to_string(root.join("report")).ok(),
            ["--files", "org.example.cli"] => Some("usr/local/bin/fixture".into()),
            ["--file-info", _] => fs::read_to_string(root.join("owner")).ok(),
            _ => None,
        }
    }
    let temp = yezi_net::test_support::private_tempdir();
    ROOT.set(temp.path().canonicalize().unwrap()).unwrap();
    let root = ROOT.get().unwrap();
    fs::write(root.join("ids"), "").unwrap();
    let dl = |name: &str| ExternalAsset {
        name: name.into(),
        method: "pkg".into(),
        verifies_download: true,
        located_before: None,
        attempt: None,
    };
    let expected = |stamp: &str| ExpectedProduct {
        product: "org.example.cli".into(),
        publisher: SOURCE.into(),
        msi_code: None,
        msi_related: vec![],
        native_stamp: Some(stamp.into()),
    };
    let write_observation = |stamp: &str, owner: &str| {
        fs::write(root.join("ids"), "org.example.cli").unwrap();
        fs::write(root.join("owner"), format!("pkgid: {owner}")).unwrap();
        fs::write(root.join("report"), format!(
            "package-id: org.example.cli\nversion: {stamp}\ninstall-time: 1234\nvolume: /\nlocation: {}",
            root.display()
        )).unwrap();
    };
    let db_path = root.join("state.sqlite");
    let open = || TestInstallerHost::new(yezi_db::Database::open(&db_path).unwrap());
    let reader = ExternalEvidenceReader {
        #[cfg(target_os = "linux")]
        rpm_inventory: |_| None,
        installer: |_, _| panic!("offline review must not open the original archive"),
        candidates: |wanted| candidates_with(wanted, &[], ROOT.get().unwrap(), query),
        program: |p| owner_with(p, &[], ROOT.get().unwrap(), query),
        located: |_, _| None,
        version: |_| None,
    };
    let id = "sample/cli";
    let host = open();
    let rev = host.db().unwrap().installation_revision(id).unwrap();
    Receipt::prepare(
        &host,
        id,
        "Fixture CLI",
        "9.0",
        false,
        None,
        None,
        Some(FreshBaseline {
            expected: expected("1.0"),
            entries: Vec::new(),
        }),
        &"a".repeat(64),
        dl("FixtureCLI-1.pkg"),
        rev,
    )
    .unwrap();
    drop(host);

    let entry = root.join("usr/local/bin/fixture");
    fs::create_dir_all(entry.parent().unwrap()).unwrap();
    fs::write(&entry, b"ordinary unchanged CLI bytes").unwrap();
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
    write_observation("1.0", "org.example.cli");
    let host = open();
    recheck_pending_external(&host, reader).await.unwrap();
    let rev = {
        let db = host.db().unwrap();
        let row = db.get_managed_record(id).unwrap().unwrap();
        assert_eq!(row.version, "1.0");
        assert_eq!(Path::new(&row.install_path), entry);
        db.installation_revision(id).unwrap()
    };
    let before = program_evidence(&entry, reader).unwrap();
    Receipt::prepare(
        &host,
        id,
        "Fixture CLI",
        "10.0",
        true,
        Some(&entry),
        Some(before),
        Some(FreshBaseline {
            expected: expected("2.0"),
            entries: Vec::new(),
        }),
        &"b".repeat(64),
        dl("FixtureCLI-2.pkg"),
        rev,
    )
    .unwrap();
    drop(host);

    // An installer return or an unrelated file owner cannot produce success.
    for (stamp, owner) in [("1.0", "org.example.cli"), ("2.0", "org.example.other")] {
        write_observation(stamp, owner);
        let host = open();
        recheck_pending_external(&host, reader).await.unwrap();
        let db = host.db().unwrap();
        assert_eq!(db.get_managed_record(id).unwrap().unwrap().version, "1.0");
        assert_eq!(db.pending_external_installations().unwrap().len(), 1);
    }
    write_observation("2.0", "org.example.cli");
    {
        let host = open();
        recheck_pending_external(&host, reader).await.unwrap();
    }
    let host = open();
    let db = host.db().unwrap();
    let installed = db.get_managed_record(id).unwrap().unwrap();
    assert_eq!(installed.version, "2.0");
    assert_eq!(
        installed.install_scope,
        Some(yezi_model::models::InstallScope::SystemInstaller)
    );
    assert_eq!(installed.install_method, "pkg");
    assert!(installed.uninstall_command.is_none());
    assert!(db.installation(id).unwrap().removal_grant.is_none());
    assert!(db.pending_external_installations().unwrap().is_empty());
    assert_eq!(fs::read(&entry).unwrap(), b"ordinary unchanged CLI bytes");
}
