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
fn bundles(
    roots: &[PathBuf],
    ids: &[String],
    mut owner: impl FnMut(&Path) -> Option<String>,
) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if !ids.iter().any(|id| pkg_id(id)) {
        return paths;
    }
    for root in roots {
        if !root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        for e in entries.flatten() {
            let app = e.path();
            if !app
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("app"))
                || !e.file_type().is_ok_and(|t| t.is_dir())
            {
                continue;
            }
            let Some(meta) = yezi_scanner::macos::read_info_plist(&app.join("Contents/Info.plist"))
            else {
                continue;
            };
            if !meta
                .identifier
                .as_ref()
                .is_some_and(|id| pkg_id(id) && ids.contains(id))
            {
                continue;
            }
            if let Some(program) = yezi_scanner::macos::checked_bundle_program(&app, &meta) {
                if owner(&program).is_some() {
                    paths.push(app);
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths
}
#[cfg(target_os = "macos")]
pub(super) fn candidates(ids: &[String]) -> Vec<PathBuf> {
    fn query(args: &[&str]) -> Option<String> {
        let out = std::process::Command::new("/usr/sbin/pkgutil")
            .env("LC_ALL", "C")
            .args(args)
            .output()
            .ok()?;
        if !out.status.success() || out.stdout.len() > 64 * 1024 {
            return None;
        }
        String::from_utf8(out.stdout).ok()
    }
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = crate::installer::paths::user_home_dir() {
        roots.push(home.join("Applications"));
    }
    bundles(&roots, ids, |program| {
        receipt_owner(&query(&["--file-info", program.to_str()?])?, |id| {
            query(&["--pkg-info", id])
        })
    })
}
#[test]
fn pkg_receipts_select_declared_identity_in_both_application_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let roots = [
        tmp.path().join("Applications"),
        tmp.path().join("user/Applications"),
    ];
    let app = |root: &Path, dir: &str, id: &str| {
        let a = root.join(format!("{dir}.app"));
        std::fs::create_dir_all(a.join("Contents/MacOS")).unwrap();
        std::fs::write(a.join("Contents/MacOS/Example"), b"test fixture program").unwrap();
        std::fs::write(a.join("Contents/Info.plist"),format!(r#"<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleDisplayName</key><string>Example</string><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleExecutable</key><string>Example</string><key>CFBundleVersion</key><string>2</string></dict></plist>"#)).unwrap();
        a
    };
    let ids = vec!["org.example.Editor".into()];
    app(&roots[0], "Old", "org.other.Editor");
    assert!(bundles(&roots, &ids, |_| Some("org.pkg".into())).is_empty());
    let wanted = app(&roots[1], "Current", "org.example.Editor");
    assert!(bundles(&roots, &ids, |_| None).is_empty());
    let report = "package-id: org.fixture.pkg\nversion: 2.0\ninstall-time: 1234";
    assert_eq!(
        bundles(&roots, &ids, |_| receipt_owner(
            "pkgid: org.fixture.pkg",
            |_| Some(report.into())
        )),
        vec![wanted.clone()]
    );
    let second = app(&roots[0], "Current", "org.example.Editor");
    assert_eq!(
        bundles(&roots, &ids, |_| Some("org.pkg".into())),
        vec![second, wanted]
    ); // Caller must resolve ambiguity.
    assert!(receipt_owner("pkgid: org.wrong.pkg", |_| Some(report.into())).is_none());
    assert!(
        receipt_owner("pkgid: org.fixture.pkg\npkgid: org.other.pkg", |_| Some(
            report.into()
        ))
        .is_none()
    );
}
