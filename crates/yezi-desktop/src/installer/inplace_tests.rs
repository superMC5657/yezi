use super::*;
use crate::installer::portable::{
    install_portable_zip_fixture, ShortcutPolicy, DEFAULT_EXTRACT_LIMITS, YEZI_MANIFEST_FILE,
};
use std::io::Write;

fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default();
    for (name, data) in files {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap();
}

fn write_targz(path: &Path, files: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    let mut tb = tar::Builder::new(gz);
    for (name, data) in files {
        let mut hdr = tar::Header::new_gnu();
        hdr.set_size(data.len() as u64);
        hdr.set_mode(0o755);
        hdr.set_cksum();
        tb.append_data(&mut hdr, *name, *data).unwrap();
    }
    tb.into_inner().unwrap().finish().unwrap();
}

#[test]
fn atomic_swap_file_updates_inplace_preserves_siblings_and_rolls_back_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let shared_bin = dir.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let target = shared_bin.join("jbgit.exe");
    let sibling = shared_bin.join("rg.exe");
    std::fs::write(&target, b"jbgit-v1").unwrap();
    std::fs::write(&sibling, b"rg-v1").unwrap();

    let v2_src = dir.path().join("jbgit-v2-windows-amd64.exe");
    std::fs::write(&v2_src, b"jbgit-v2").unwrap();

    let res = atomic_swap_file(&v2_src, &target).unwrap();
    assert_eq!(res, target);
    assert_eq!(std::fs::read(&target).unwrap(), b"jbgit-v2");
    assert_eq!(std::fs::read(&sibling).unwrap(), b"rg-v1");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "executable bit must be preserved/set");
    }

    // 注入第 2 步 rename 失败，验证 Windows 下回滚恢复 v2
    let v3_src = dir.path().join("jbgit-v3.exe");
    std::fs::write(&v3_src, b"jbgit-v3").unwrap();
    let mut step = 0usize;
    let err = atomic_swap_file_with(&v3_src, &target, |from, to| {
        step += 1;
        let fail_step = if cfg!(target_os = "windows") { 2 } else { 1 };
        if step == fail_step {
            return Err(io::Error::other("injected swap failure"));
        }
        std::fs::rename(from, to)
    })
    .unwrap_err();
    assert!(
        err.contains("已回滚") || err.contains("原子替换"),
        "unexpected err: {err}"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"jbgit-v2");
    assert_eq!(std::fs::read(&sibling).unwrap(), b"rg-v1");
}

#[test]
fn extract_single_binary_for_inplace_skips_docs_and_rejects_multi_dll_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let shared_bin = dir.path().join("bin");
    std::fs::create_dir_all(&shared_bin).unwrap();
    let target = shared_bin.join("jbgit.exe");
    std::fs::write(&target, b"jbgit-v1").unwrap();

    let zip_path = dir.path().join("jbgit-v2.zip");
    write_zip(
        &zip_path,
        &[
            ("jbgit-v2/jbgit.exe", b"jbgit-v2-from-zip"),
            ("jbgit-v2/README.md", b"# readme"),
            ("jbgit-v2/LICENSE", b"MIT"),
        ],
    );

    extract_single_binary_for_inplace(&zip_path, &AssetKind::PortableZip, &target, &["jbgit"])
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"jbgit-v2-from-zip");
    assert!(!shared_bin.join("README.md").exists());
    assert!(!shared_bin.join("LICENSE").exists());

    // Tarball 单文件同样支持
    let tgz_path = dir.path().join("jbgit-v3.tar.gz");
    write_targz(
        &tgz_path,
        &[
            ("jbgit-v3/jbgit.exe", b"jbgit-v3-from-tgz"),
            ("jbgit-v3/README.md", b"# readme"),
        ],
    );
    extract_single_binary_for_inplace(&tgz_path, &AssetKind::PortableTarball, &target, &["jbgit"])
        .unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), b"jbgit-v3-from-tgz");

    // 含 DLL 运行依赖的多文件归档必须拒绝污染共享目录
    let dll_zip = dir.path().join("multi.zip");
    write_zip(&dll_zip, &[("jbgit.exe", b"v4"), ("core.dll", b"dll")]);
    let err =
        extract_single_binary_for_inplace(&dll_zip, &AssetKind::PortableZip, &target, &["jbgit"])
            .unwrap_err();
    assert!(err.contains("运行依赖文件"), "err: {err}");
    assert_eq!(std::fs::read(&target).unwrap(), b"jbgit-v3-from-tgz");
}

fn fixture_overlay(
    archive: &Path,
    app_dir: &Path,
    entry: &Path,
    extra_tokens: &[&str],
    relocate: impl FnMut(&Path, &Path, &str) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let expected = super::super::single_file::proof(entry)?;
    overlay_external(
        archive,
        &AssetKind::PortableZip,
        Overlay {
            target_dir: app_dir,
            extra_tokens,
            entry,
            expected: &expected,
            host: TargetHost::current(),
        },
        |_, _, _| Ok(()), // This fixture exercises transaction mechanics with inert bytes.
        |_| Ok(()),       // SQLite evidence is covered at the engine boundary.
        relocate,
    )
}

#[test]
fn overlay_external_dedicated_dir_preserves_user_data_and_rolls_back_on_error() {
    let dir = yezi_net::test_support::private_tempdir();
    let app_dir = dir.path().join("PortableApps").join("MyApp");
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    let entry = app_dir.join("app.exe");
    std::fs::write(&entry, b"app-v1").unwrap();
    std::fs::write(app_dir.join("core.dll"), b"core-v1").unwrap();
    std::fs::write(app_dir.join("config.yaml"), b"user-config-keep").unwrap();
    std::fs::write(app_dir.join("data/user.db"), b"user-db-keep").unwrap();

    let v2_zip = dir.path().join("myapp-v2.zip");
    write_zip(
        &v2_zip,
        &[("app.exe", b"app-v2"), ("core.dll", b"external-owned")],
    );
    let conflict = fixture_overlay(&v2_zip, &app_dir, &entry, &[], protected_move).unwrap_err();
    assert!(conflict.contains("冲突"));
    assert_eq!(std::fs::read(&entry).unwrap(), b"app-v1");
    assert_eq!(std::fs::read(app_dir.join("core.dll")).unwrap(), b"core-v1");

    write_zip(
        &v2_zip,
        &[
            ("MyApp-v2/app.exe", b"app-v2"),
            ("MyApp-v2/extra.dll", b"extra-v2"),
        ],
    );
    let backup = fixture_overlay(&v2_zip, &app_dir, &entry, &[], protected_move).unwrap();
    assert_eq!(std::fs::read(backup).unwrap(), b"app-v1");
    assert_eq!(std::fs::read(&entry).unwrap(), b"app-v2");
    assert_eq!(
        std::fs::read(app_dir.join("extra.dll")).unwrap(),
        b"extra-v2"
    );

    // Inject a failure while promoting the new main, after an addition and
    // parking the previous program. Only the verified addition is rolled back.
    let v3_zip = dir.path().join("myapp-v3.zip");
    write_zip(&v3_zip, &[("app.exe", b"app-v3"), ("new3.dll", b"new3-v3")]);
    let err = fixture_overlay(&v3_zip, &app_dir, &entry, &[], |from, to, expected| {
        if to == entry.as_path() && from.file_name() == Some(std::ffi::OsStr::new("app.exe")) {
            return Err("injected mid-overlay lock".into());
        }
        protected_move(from, to, expected)
    })
    .unwrap_err();
    assert!(err.contains("已回滚"), "{err}");
    assert_eq!(std::fs::read(&entry).unwrap(), b"app-v2");
    assert_eq!(std::fs::read(app_dir.join("core.dll")).unwrap(), b"core-v1");
    assert!(!app_dir.join("new3.dll").exists());
    assert_eq!(
        std::fs::read(app_dir.join("config.yaml")).unwrap(),
        b"user-config-keep"
    );
    assert_eq!(
        std::fs::read(app_dir.join("data/user.db")).unwrap(),
        b"user-db-keep"
    );
}

#[test]
fn resolve_safe_file_target_blocks_external_pm_and_unc_and_protected_dirs() {
    assert!(resolve_safe_file_target(Path::new(r"\\server\share\jbgit.exe")).is_err());
    assert!(resolve_safe_file_target(Path::new("C:\\bin\\bad\nfile.exe")).is_err());
    assert!(preflight_parent_writable(Path::new("C:\\bin\\bad\0dir")).is_err());
    assert!(
        resolve_safe_file_target(Path::new(r"C:\Users\u\scoop\apps\jbgit\current\jbgit.exe"))
            .is_err()
    );
    assert!(
        resolve_safe_file_target(Path::new("/opt/homebrew/Cellar/jbgit/1.0/bin/jbgit")).is_err()
    );
    assert!(resolve_safe_file_target(Path::new(r"C:\Windows\System32\tool.exe")).is_err());
}

#[test]
fn overlay_external_dedicated_dir_accepts_hyphenated_dir_and_extra_tokens() {
    let dir = yezi_net::test_support::private_tempdir();
    let app_dir = dir.path().join("PortableApps").join("my-app");
    std::fs::create_dir_all(&app_dir).unwrap();
    let entry = app_dir.join("myapp.exe");
    std::fs::write(&entry, b"v1").unwrap();
    let zip_path = dir.path().join("update.zip");
    write_zip(
        &zip_path,
        &[("myapp.exe", b"v2"), ("myapp-helper.exe", b"helper-v2")],
    );
    let backup = fixture_overlay(&zip_path, &app_dir, &entry, &["my-app"], protected_move).unwrap();
    assert_eq!(std::fs::read(&entry).unwrap(), b"v2");
    assert_eq!(std::fs::read(backup).unwrap(), b"v1");
    assert_eq!(
        std::fs::read(app_dir.join("myapp-helper.exe")).unwrap(),
        b"helper-v2"
    );
    assert!(fixture_overlay(&zip_path, &app_dir, &entry, &["my-app"], protected_move).is_err());
}

#[test]
fn overlay_respects_journal_failure_and_late_collisions() {
    let dir = yezi_net::test_support::private_tempdir();
    let app = dir.path().join("MyApp");
    std::fs::create_dir(&app).unwrap();
    let entry = app.join("app.exe");
    let additional = app.join("new.dll");
    std::fs::write(&entry, b"original").unwrap();
    let archive = dir.path().join("update.zip");
    write_zip(
        &archive,
        &[("app.exe", b"new program"), ("new.dll", b"packaged")],
    );
    let expected = super::super::single_file::proof(&entry).unwrap();
    let failed = overlay_external(
        &archive,
        &AssetKind::PortableZip,
        Overlay {
            target_dir: &app,
            extra_tokens: &[],
            entry: &entry,
            expected: &expected,
            host: TargetHost::current(),
        },
        |_, _, _| Ok(()),
        |_| Err("journal rejected fixture".into()),
        |_, _, _| panic!("must not mutate before durable intent"),
    )
    .unwrap_err();
    assert!(failed.contains("journal rejected"));
    assert!(!additional.exists());
    assert_eq!(std::fs::read(&entry).unwrap(), b"original");

    let failed = fixture_overlay(&archive, &app, &entry, &[], |src, dest, expected| {
        if dest == additional.as_path() {
            std::fs::write(dest, b"late user file").unwrap();
        }
        protected_move(src, dest, expected)
    })
    .unwrap_err();
    assert!(failed.contains("已回滚"));
    assert_eq!(std::fs::read(additional).unwrap(), b"late user file");
    assert_eq!(std::fs::read(entry).unwrap(), b"original");
}

#[cfg(unix)]
#[test]
fn overlay_rejects_linked_parent_without_writing_through_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("MyApp");
    let outside = dir.path().join("user-files");
    std::fs::create_dir(&app).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, app.join("data")).unwrap();
    let entry = app.join("app.exe");
    std::fs::write(&entry, b"v1").unwrap();
    let archive = dir.path().join("update.zip");
    write_zip(&archive, &[("app.exe", b"v2"), ("data/new.dll", b"inert")]);
    assert!(fixture_overlay(&archive, &app, &entry, &[], protected_move).is_err());
    assert_eq!(std::fs::read(&entry).unwrap(), b"v1");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn symlink_to_user_file_updates_real_target_while_preserving_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let real_v1 = dir.path().join("store").join("jbgit-real");
    std::fs::create_dir_all(real_v1.parent().unwrap()).unwrap();
    std::fs::write(&real_v1, b"v1").unwrap();

    let link_dir = dir.path().join("bin");
    std::fs::create_dir_all(&link_dir).unwrap();
    let link_path = link_dir.join("jbgit");
    std::os::unix::fs::symlink(&real_v1, &link_path).unwrap();

    let v2_src = dir.path().join("jbgit-v2");
    std::fs::write(&v2_src, b"v2").unwrap();
    atomic_swap_file(&v2_src, &link_path).unwrap();

    assert!(std::fs::symlink_metadata(&link_path)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read(&real_v1).unwrap(), b"v2");
    assert_eq!(std::fs::read(&link_path).unwrap(), b"v2");
}

#[test]
fn yezi_portable_manifest_preserves_user_data_on_upgrade() {
    let dir = yezi_net::test_support::private_tempdir();
    let v1_zip = dir.path().join("v1.zip");
    write_zip(
        &v1_zip,
        &[
            ("foo-1.0/app.exe", b"app-v1"),
            ("foo-1.0/old-plugin.dll", b"old-dll"),
        ],
    );

    let app_dir = dir.path().join("yezi-apps").join("owner-foo");
    install_portable_zip_fixture(
        &v1_zip,
        "Foo",
        "owner/foo",
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
        ShortcutPolicy::Never,
    )
    .unwrap();
    assert!(app_dir.join(YEZI_MANIFEST_FILE).is_file());
    assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), b"app-v1");

    // 用户自建配置与数据文件
    std::fs::create_dir_all(app_dir.join("data")).unwrap();
    std::fs::write(app_dir.join("config.yaml"), b"my-yaml").unwrap();
    std::fs::write(app_dir.join("data").join("state.db"), b"my-db").unwrap();

    let v2_zip = dir.path().join("v2.zip");
    write_zip(
        &v2_zip,
        &[
            ("foo-2.0/app.exe", b"app-v2"),
            ("foo-2.0/new-plugin.dll", b"new-dll"),
        ],
    );
    let upgrade = install_portable_zip_fixture(
        &v2_zip,
        "Foo",
        "owner/foo",
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
        ShortcutPolicy::Never,
    );
    if cfg!(target_os = "macos") {
        let err = upgrade.expect_err("unverified ACLs must block migration");
        assert!(err.contains("macOS 扩展 ACL"), "{err}");
        assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), b"app-v1");
        assert_eq!(
            std::fs::read(app_dir.join("old-plugin.dll")).unwrap(),
            b"old-dll"
        );
        assert!(!app_dir.join("new-plugin.dll").exists());
    } else {
        upgrade.unwrap();
        assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), b"app-v2");
        assert_eq!(
            std::fs::read(app_dir.join("new-plugin.dll")).unwrap(),
            b"new-dll"
        );
        assert!(
            !app_dir.join("old-plugin.dll").exists(),
            "obsolete v1 tracked file must be removed"
        );
    }
    assert_eq!(
        std::fs::read(app_dir.join("config.yaml")).unwrap(),
        b"my-yaml"
    );
    assert_eq!(
        std::fs::read(app_dir.join("data").join("state.db")).unwrap(),
        b"my-db"
    );
}

#[test]
fn zip_strips_single_top_level_dir_but_keeps_multi_root_and_app_bundle() {
    let dir = yezi_net::test_support::private_tempdir();
    let multi_zip = dir.path().join("multi.zip");
    write_zip(
        &multi_zip,
        &[("bin/foo.exe", b"foo"), ("lib/a.dll", b"dll")],
    );
    let multi_dir = dir.path().join("multi-out");
    install_portable_zip_fixture(
        &multi_zip,
        "Foo",
        "owner/foo",
        &multi_dir,
        DEFAULT_EXTRACT_LIMITS,
        ShortcutPolicy::Never,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(multi_dir.join("bin").join("foo.exe")).unwrap(),
        b"foo"
    );
    assert_eq!(
        std::fs::read(multi_dir.join("lib").join("a.dll")).unwrap(),
        b"dll"
    );

    // .app bundle 顶层不得被剥离成 Contents/
    let app_zip = dir.path().join("mac.app.zip");
    write_zip(&app_zip, &[("Cool.app/Contents/Info.plist", b"<plist/>")]);
    let app_out = dir.path().join("mac-out");
    let promoted = crate::installer::portable::unpack_zip_to_staging(
        &app_zip,
        &app_out,
        DEFAULT_EXTRACT_LIMITS,
    )
    .unwrap();
    assert_eq!(promoted, app_out);
    assert!(app_out
        .join("Cool.app")
        .join("Contents")
        .join("Info.plist")
        .is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn linux_executable_destination_distinguishes_actual_mount_options_without_writing() {
    use rustix::fs::{statvfs, StatVfsMountFlags};
    let host = TargetHost::current();
    let dir = tempfile::tempdir().unwrap();
    assert!(executable_destination(&dir.path().join("not-created"), host).is_ok());
    assert!(!dir.path().join("not-created").exists());
    let disabled = Path::new("/proc");
    assert!(statvfs(disabled)
        .unwrap()
        .f_flag
        .contains(StatVfsMountFlags::NOEXEC));
    assert!(executable_destination(disabled, host)
        .unwrap_err()
        .contains("noexec"));
}

#[cfg(target_os = "linux")]
#[test]
fn executable_destination_distinguishes_private_exec_and_real_noexec_mount() {
    use rustix::fs::{statvfs, StatVfsMountFlags};
    let t = tempfile::tempdir().unwrap();
    let host = yezi_assets::TargetHost::current();
    let normal = t.path().canonicalize().unwrap();
    let flags = statvfs(&normal).unwrap().f_flag;
    if !flags.intersects(StatVfsMountFlags::NOEXEC | StatVfsMountFlags::RDONLY) {
        super::executable_destination(&normal, host).unwrap();
    }
    let noexec = ["/proc", "/sys", "/dev/shm"]
        .into_iter()
        .map(std::path::Path::new)
        .find(|p| statvfs(*p).is_ok_and(|m| m.f_flag.contains(StatVfsMountFlags::NOEXEC)));
    if let Some(dir) = noexec {
        // Pure inspection: never create files or call any installer here.
        let err = super::executable_destination(dir, host).unwrap_err();
        assert!(err.contains("noexec") && err.contains("仅下载"), "{err}");
    } else {
        eprintln!("no native noexec mount visible; mount evidence is not available");
    }
}
