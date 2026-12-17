use super::*;

const MAX_EXTRACT_TOTAL_BYTES: u64 = DEFAULT_EXTRACT_LIMITS.max_total_bytes;
const MAX_EXTRACT_ENTRIES: usize = DEFAULT_EXTRACT_LIMITS.max_entries;

fn tiny_limits(max_total_bytes: u64, max_entries: usize) -> ExtractLimits {
    ExtractLimits {
        max_total_bytes,
        max_entries,
    }
}

/// 把 ZIP 中所有本地头与中央目录记录的「未压缩大小」字段改写为 `fake`，模拟谎报声明的炸弹包。
fn forge_zip_uncompressed_size(bytes: &mut [u8], fake: u32) {
    let fake = fake.to_le_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        match &bytes[i..i + 4] {
            [0x50, 0x4b, 0x03, 0x04] if i + 26 <= bytes.len() => {
                bytes[i + 22..i + 26].copy_from_slice(&fake);
                i += 4;
            }
            [0x50, 0x4b, 0x01, 0x02] if i + 28 <= bytes.len() => {
                bytes[i + 24..i + 28].copy_from_slice(&fake);
                i += 4;
            }
            _ => i += 1,
        }
    }
}

fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
    let f = std::fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(data).unwrap();
    }
    zw.finish().unwrap();
}

#[test]
fn quota_rejects_entry_overflow_and_byte_bomb() {
    let l = DEFAULT_EXTRACT_LIMITS;
    assert!(check_extract_quota(l, 0, 1024, 10).is_ok());
    assert!(check_extract_quota(l, MAX_EXTRACT_TOTAL_BYTES - 1, 1, 1).is_ok());
    assert!(check_extract_quota(l, 0, 0, MAX_EXTRACT_ENTRIES + 1).is_err());
    assert!(check_extract_quota(l, MAX_EXTRACT_TOTAL_BYTES - 1, 2, 1).is_err());
    // u64 溢出饱和判定不 panic
    assert!(check_extract_quota(l, u64::MAX, 1, 1).is_err());
}

#[test]
fn copy_capped_stops_at_remaining_plus_one() {
    let limits = tiny_limits(8, 10);
    let mut sink = Vec::new();
    let err = copy_capped(&mut io::repeat(b'x'), &mut sink, 8, limits).unwrap_err();
    assert!(err.contains("疑似归档炸弹"), "{err}");
    assert_eq!(sink.len(), 9, "写入量必须硬限在 remaining + 1");
    let mut sink = Vec::new();
    let n = copy_capped(&mut &b"12345678"[..], &mut sink, 8, limits).unwrap();
    assert_eq!(n, 8, "恰好用满配额放行");
}

#[test]
fn rollback_removes_only_tracked_files_and_created_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let keep = dir.path().join("keep.txt");
    let gone = dir.path().join("gone.txt");
    std::fs::write(&keep, b"k").unwrap();
    std::fs::write(&gone, b"g").unwrap();
    let mut created = Vec::new();
    let nested = dir.path().join("newdir").join("nested");
    create_dir_all_tracked(&nested, &mut created).unwrap();
    rollback_extracted(std::slice::from_ref(&gone), &created);
    assert!(keep.exists(), "untracked file must survive rollback");
    assert!(!gone.exists(), "tracked file must be removed");
    assert!(!nested.exists(), "created nested dir must be removed");
    assert!(
        !dir.path().join("newdir").exists(),
        "created parent dir must be removed deepest-first"
    );
    assert!(dir.path().exists(), "pre-existing base dir must survive");
}

#[test]
fn rollback_keeps_pre_existing_directories() {
    let dir = tempfile::tempdir().unwrap();
    // 目录已存在（更新安装场景）：不得记录、不得在回滚时删除。
    let mut created = Vec::new();
    create_dir_all_tracked(dir.path(), &mut created).unwrap();
    assert!(created.is_empty(), "existing dir must not be tracked");
    rollback_extracted(&[], &created);
    assert!(
        dir.path().exists(),
        "pre-existing dir must survive rollback"
    );
}

#[test]
fn create_dir_all_tracked_propagates_error() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let mut created = Vec::new();
    assert!(create_dir_all_tracked(&blocker.join("sub"), &mut created).is_err());
    assert!(created.is_empty());
}

#[test]
fn portable_catalog_entry_is_not_mistaken_for_an_auxiliary_installer() {
    let dir = yezi_net::test_support::private_tempdir();
    let name = "BCUninstaller";
    let id = "bcuninstaller/bulk-crap-uninstaller";
    let main = "Bulk-Crap-Uninstaller.exe";
    let archive = dir.path().join("package.zip");
    let app = dir.path().join("portable");
    assert!(yezi_scanner::AppScanner::is_auxiliary_executable_name(main));
    assert!(super::super::managed::is_declared_entry(name, id, main));
    assert!(!super::super::managed::is_declared_entry(
        name,
        "other/bulk-crap-uninstaller",
        main
    ));
    write_zip(
        &archive,
        &[
            (main, b"app"),
            ("unins000.exe", b"remove"),
            ("update.exe", b"update"),
        ],
    );
    let entry = install_portable_archive_entry(
        &archive,
        &super::super::AssetKind::PortableZip,
        name,
        id,
        &app,
        DEFAULT_EXTRACT_LIMITS,
        StagingPolicy {
            host: yezi_assets::TargetHost::new(
                yezi_assets::DetectedOs::Windows,
                yezi_assets::DetectedArch::X86_64,
            ),
            validate: fixture_validate,
            shortcuts: ShortcutPolicy::Never,
            destination: DirectoryDestination::Fresh,
            journal: super::super::review::Previous::fixture(),
        },
    )
    .unwrap();
    assert_eq!(entry.main, app.join(main));
    assert_eq!(
        single_manifest_exe(&app, name, id).unwrap().as_deref(),
        Some(main)
    );
    for auxiliary in [
        "update.exe",
        "setup.exe",
        "helper.exe",
        "uninstall.exe",
        "BCUninstaller-setup.exe",
    ] {
        write_zip(&archive, &[(auxiliary, b"not the app")]);
        assert!(install_portable_zip_fixture(
            &archive,
            name,
            id,
            &app,
            DEFAULT_EXTRACT_LIMITS,
            ShortcutPolicy::Never
        )
        .is_err());
        assert_eq!(std::fs::read(&entry.main).unwrap(), b"app");
    }
}

#[test]
fn windows_staged_marker_never_replaces_the_existing_program() {
    let dir = yezi_net::test_support::private_tempdir();
    let app = dir.path().join("portable");
    let archive = dir.path().join("update.zip");
    let policy = StagingPolicy {
        host: yezi_assets::TargetHost::new(
            yezi_assets::DetectedOs::Windows,
            yezi_assets::DetectedArch::X86_64,
        ),
        validate: fixture_validate,
        shortcuts: ShortcutPolicy::Never,
        destination: DirectoryDestination::Fresh,
        journal: super::super::review::Previous::fixture(),
    };
    let install = || {
        install_portable_archive_entry(
            &archive,
            &super::super::AssetKind::PortableZip,
            "Tool",
            "owner/tool",
            &app,
            DEFAULT_EXTRACT_LIMITS,
            StagingPolicy {
                destination: fixture_destination(&app).unwrap(),
                ..policy.clone()
            },
        )
    };
    write_zip(&archive, &[("tool.exe", b"v1")]);
    assert_eq!(install().unwrap().main, app.join("tool.exe"));
    let manifest = std::fs::read(app.join(YEZI_MANIFEST_FILE)).unwrap();
    std::fs::write(app.join("preferences.json"), b"user").unwrap();
    for marker in ["tool", "tool.txt", "helper.exe", "setup.exe", "update.exe"] {
        write_zip(&archive, &[(marker, b"not a program")]);
        assert!(install().is_err(), "{marker}");
        assert_eq!(std::fs::read(app.join("tool.exe")).unwrap(), b"v1");
        assert_eq!(
            std::fs::read(app.join(YEZI_MANIFEST_FILE)).unwrap(),
            manifest
        );
        assert_eq!(
            std::fs::read(app.join("preferences.json")).unwrap(),
            b"user"
        );
    }
    write_zip(&archive, &[("tool.exe", b"")]);
    assert!(install().is_err());
    assert_eq!(std::fs::read(app.join("tool.exe")).unwrap(), b"v1");
}

#[cfg(unix)]
#[test]
fn executable_bits_only_authorize_plain_programs_on_unix_targets() {
    use std::os::unix::fs::PermissionsExt;
    use yezi_assets::DetectedOs::{Linux, MacOS, Windows};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tool");
    let probe = |os| {
        super::super::managed::program_entry_for(dir.path(), "Tool", "owner/tool", os).unwrap()
    };
    std::fs::write(&path, b"tool").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(probe(Linux).is_none());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(probe(Linux).as_ref(), Some(&path));
    assert_eq!(probe(MacOS).as_ref(), Some(&path));
    assert!(probe(Windows).is_none());
}

#[test]
fn zip_install_extracts_entries_and_tracks_quota() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("app.zip");
    write_zip(
        &zip_path,
        &[
            ("myapp/app.exe", b"fake-exe-bytes"),
            ("myapp/data/readme.txt", b"hello"),
        ],
    );

    let base = yezi_net::test_support::private_tempdir();
    let res =
        super::install_portable_zip(&zip_path, "owner/repo", Some(base.path().to_str().unwrap()));
    assert!(res.is_ok(), "normal zip must extract: {:?}", res.err());
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(
        "owner/repo",
        Some(base.path().to_str().unwrap()),
    );
    // ZIP 与 tar 归一剥离唯一顶层包装目录：myapp/* 落在 app_dir 根。
    assert!(app_dir.join("app.exe").is_file());
    assert!(app_dir.join("data").join("readme.txt").is_file());
}

#[test]
fn zip_with_forged_small_declared_size_is_capped_and_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("bomb.zip");
    let payload = vec![b'z'; 4096];
    write_zip(
        &zip_path,
        &[("myapp/ok.txt", b"ok"), ("myapp/bomb.bin", &payload)],
    );
    let mut bytes = std::fs::read(&zip_path).unwrap();
    forge_zip_uncompressed_size(&mut bytes, 1);
    std::fs::write(&zip_path, &bytes).unwrap();

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    let err = install_portable_zip_into(&zip_path, "owner/repo", &app_dir, tiny_limits(1024, 100))
        .expect_err("实际体积超配额必须中止");
    assert!(
        err.contains("声明大小不可信"),
        "必须由实际拷贝硬限拦下: {err}"
    );
    assert!(err.contains("已回滚"), "{err}");
    assert!(
        !app_dir.exists(),
        "本次新建的 app_dir 与已写文件必须整体回滚"
    );
}

#[test]
fn zip_entry_count_includes_directories() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("dirs.zip");
    let f = std::fs::File::create(&zip_path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    for i in 0..5 {
        zw.add_directory(format!("d{i}/"), zip::write::SimpleFileOptions::default())
            .unwrap();
    }
    zw.finish().unwrap();

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    let err = install_portable_zip_into(&zip_path, "owner/repo", &app_dir, tiny_limits(1024, 3))
        .expect_err("纯目录条目同样受条目上限约束");
    assert!(err.contains("条目数"), "{err}");
    assert!(!app_dir.exists());
}

#[test]
fn zip_symlink_entries_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("link.zip");
    let f = std::fs::File::create(&zip_path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    zw.add_symlink(
        "myapp/escape",
        "../../outside",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zw.start_file("myapp/repo.exe", zip::write::SimpleFileOptions::default())
        .unwrap();
    zw.write_all(b"app").unwrap();
    zw.start_file("myapp/a.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    zw.write_all(b"a").unwrap();
    zw.finish().unwrap();

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    install_portable_zip_into(&zip_path, "owner/repo", &app_dir, DEFAULT_EXTRACT_LIMITS).unwrap();
    assert!(app_dir.join("a.txt").is_file());
    assert!(
        std::fs::symlink_metadata(app_dir.join("escape")).is_err(),
        "软链条目不得落盘"
    );
}

#[test]
fn zip_corrupt_entry_rolls_back_partial_output() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("corrupt.zip");
    write_zip(
        &zip_path,
        &[
            ("myapp/first.txt", b"first"),
            ("myapp/second.txt", &[b's'; 2048]),
        ],
    );
    // 破坏第二个条目的压缩数据：解码或 CRC 校验失败。
    let mut bytes = std::fs::read(&zip_path).unwrap();
    let second = bytes
        .windows(16)
        .position(|w| w == b"myapp/second.txt")
        .unwrap();
    for b in bytes.iter_mut().skip(second + 16).take(8) {
        *b = 0xff;
    }
    std::fs::write(&zip_path, &bytes).unwrap();

    let base = tempfile::tempdir().unwrap();
    let app_dir = base.path().join("app");
    let res = install_portable_zip_into(&zip_path, "owner/repo", &app_dir, DEFAULT_EXTRACT_LIMITS);
    assert!(res.is_err(), "损坏条目必须报错");
    assert!(!app_dir.exists(), "错误路径必须回滚已解出的文件与目录");
}

fn append_tar_file<W: Write>(tb: &mut tar::Builder<W>, path: &str, data: &[u8], mode: u32) {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_cksum();
    tb.append_data(&mut header, path, data).unwrap();
}

#[test]
fn tar_install_extracts_entries_within_quota() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("app.tar");
    let f = std::fs::File::create(&tar_path).unwrap();
    {
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "myapp/data.txt", b"hello", 0o644);
        #[cfg(windows)]
        append_tar_file(&mut tb, "myapp/bin/run.exe", b"program", 0o755);
        append_tar_file(&mut tb, "myapp/bin/run", b"#!/x", 0o755);
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let res = super::install_portable_tarball(
        &tar_path,
        "owner/run",
        Some(base.path().to_str().unwrap()),
    );
    assert!(res.is_ok(), "normal tar must extract: {:?}", res.err());
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(
        "owner/run",
        Some(base.path().to_str().unwrap()),
    );
    // tar 通道剥顶层目录（与 zip 归一）：myapp/* 落在 app_dir 根。
    assert!(app_dir.join("data.txt").is_file());
    assert!(app_dir.join("bin").join("run").is_file());
}

#[test]
fn tar_over_byte_quota_aborts_and_rolls_back() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("big.tar");
    let f = std::fs::File::create(&tar_path).unwrap();
    {
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "myapp/a.txt", b"small", 0o644);
        append_tar_file(&mut tb, "myapp/deep/b.bin", &[b'b'; 4096], 0o644);
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    let err =
        install_portable_tarball_into(&tar_path, "owner/repo", &app_dir, tiny_limits(1024, 100))
            .expect_err("超配额必须中止");
    assert!(err.contains("已回滚"), "{err}");
    assert!(!app_dir.exists(), "已写文件与新建目录必须整体回滚");
}

#[test]
fn tar_with_forged_small_header_is_capped_and_rolled_back() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("forged.tar");
    let mut f = std::fs::File::create(&tar_path).unwrap();
    {
        let mut tb = std::mem::ManuallyDrop::new(tar::Builder::new(&mut f));
        append_tar_file(&mut tb, "myapp/ok.txt", b"ok", 0o644);
        let pax_body = b"13 size=4096\n";
        let mut pax_hdr = tar::Header::new_ustar();
        pax_hdr.set_entry_type(tar::EntryType::XHeader);
        pax_hdr.set_size(pax_body.len() as u64);
        pax_hdr.set_mode(0o644);
        pax_hdr.set_cksum();
        tb.append_data(&mut pax_hdr, "PaxHeader/bomb.bin", &pax_body[..])
            .unwrap();
    }
    // 紧随 PAX 扩展头写入 ustar 头部声明 size=0 的条目，后接 4096 字节载荷：
    // `entry.header().size()` 返回 0（绕过预检），必须由 `copy_capped` 硬限拦下并回滚。
    let mut forged_hdr = tar::Header::new_ustar();
    forged_hdr.set_entry_type(tar::EntryType::Regular);
    forged_hdr.set_path("myapp/deep/bomb.bin").unwrap();
    forged_hdr.set_size(0);
    forged_hdr.set_mode(0o644);
    forged_hdr.set_cksum();
    f.write_all(forged_hdr.as_bytes()).unwrap();
    f.write_all(&[b'b'; 4096]).unwrap();
    f.write_all(&[0u8; 1024]).unwrap();

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    let err =
        install_portable_tarball_into(&tar_path, "owner/repo", &app_dir, tiny_limits(1024, 100))
            .expect_err("谎报小头部声明的实际超配额 tar 必须中止");
    assert!(
        err.contains("声明大小不可信"),
        "必须由实际拷贝硬限拦下: {err}"
    );
    assert!(err.contains("已回滚"), "{err}");
    assert!(!app_dir.exists(), "已写文件与新建目录必须整体回滚");
}

#[test]
fn tar_entry_count_includes_symlinks_and_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("links.tar");
    let f = std::fs::File::create(&tar_path).unwrap();
    {
        let mut tb = tar::Builder::new(f);
        for i in 0..5 {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            header.set_mode(0o777);
            tb.append_link(&mut header, format!("myapp/l{i}"), "target")
                .unwrap();
        }
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("app");
    let err =
        install_portable_tarball_into(&tar_path, "owner/repo", &app_dir, tiny_limits(1024, 3))
            .expect_err("软链条目同样受条目上限约束");
    assert!(err.contains("条目数"), "{err}");
    assert!(!app_dir.exists());
}

/// 构造带原始任意路径（含 `../`、绝对路径、Windows 盘符前缀）的 ustar 条目并写入流。
fn write_raw_tar_entry<W: Write>(
    out: &mut W,
    raw_path: &[u8],
    entry_type: tar::EntryType,
    link_name: Option<&[u8]>,
    data: &[u8],
) {
    let mut hdr = tar::Header::new_ustar();
    hdr.set_entry_type(entry_type);
    hdr.set_size(data.len() as u64);
    hdr.set_mode(0o644);
    {
        let bytes = hdr.as_mut_bytes();
        let n = raw_path.len().min(100);
        bytes[..n].copy_from_slice(&raw_path[..n]);
        if let Some(link) = link_name {
            let ln = link.len().min(100);
            bytes[157..157 + ln].copy_from_slice(&link[..ln]);
        }
    }
    hdr.set_cksum();
    out.write_all(hdr.as_bytes()).unwrap();
    out.write_all(data).unwrap();
    let rem = data.len() % 512;
    if rem != 0 {
        out.write_all(&vec![0u8; 512 - rem]).unwrap();
    }
}

#[test]
fn zip_slip_absolute_and_windows_prefix_entries_are_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("slip.zip");
    write_zip(
        &zip_path,
        &[
            ("../escape1.txt", b"pwn1"),
            ("myapp/../../escape2.txt", b"pwn2"),
            ("/abs_escape.txt", b"pwn3"),
            (r"\win_abs_escape.txt", b"pwn6"),
            (r"C:\evil_escape.txt", b"pwn4"),
            (r"..\win_escape.txt", b"pwn5"),
            ("myapp/safe.txt", b"safe"),
            ("myapp/repo.exe", b"app"),
        ],
    );

    let base = yezi_net::test_support::private_tempdir();
    let nested_parent = base.path().join("apps");
    let app_dir = nested_parent.join("target");
    install_portable_zip_into(&zip_path, "owner/repo", &app_dir, DEFAULT_EXTRACT_LIMITS).unwrap();

    assert_eq!(std::fs::read(app_dir.join("safe.txt")).unwrap(), b"safe");
    assert!(!nested_parent.join("escape1.txt").exists());
    assert!(!nested_parent.join("escape2.txt").exists());
    assert!(!nested_parent.join("win_escape.txt").exists());
    assert!(!base.path().join("escape1.txt").exists());
    assert!(!base.path().join("escape2.txt").exists());
    assert!(!app_dir.join("abs_escape.txt").exists());
    assert!(!app_dir.join("evil_escape.txt").exists());
    for entry in std::fs::read_dir(&app_dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.contains("escape"),
            "unexpected escaped entry in app_dir: {name}"
        );
    }
}

#[test]
fn tar_traversal_absolute_windows_prefix_and_hardlink_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("evil.tar");
    {
        let mut f = std::fs::File::create(&tar_path).unwrap();
        write_raw_tar_entry(
            &mut f,
            b"../escape1.txt",
            tar::EntryType::Regular,
            None,
            b"pwn1",
        );
        write_raw_tar_entry(
            &mut f,
            b"myapp/../../escape2.txt",
            tar::EntryType::Regular,
            None,
            b"pwn2",
        );
        write_raw_tar_entry(
            &mut f,
            b"/etc/yezi_evil.txt",
            tar::EntryType::Regular,
            None,
            b"pwn3",
        );
        write_raw_tar_entry(
            &mut f,
            br"C:\evil\win.txt",
            tar::EntryType::Regular,
            None,
            b"pwn4",
        );
        write_raw_tar_entry(
            &mut f,
            br"..\win_escape.txt",
            tar::EntryType::Regular,
            None,
            b"pwn5",
        );
        write_raw_tar_entry(
            &mut f,
            b"myapp/hardlink_escape",
            tar::EntryType::Link,
            Some(b"../../outside_secret"),
            b"",
        );
        write_raw_tar_entry(
            &mut f,
            b"myapp/safe.txt",
            tar::EntryType::Regular,
            None,
            b"ok",
        );
        write_raw_tar_entry(
            &mut f,
            b"myapp/repo.exe",
            tar::EntryType::Regular,
            None,
            b"app",
        );
        // tar 结束双 512 零块
        f.write_all(&[0u8; 1024]).unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let nested_parent = base.path().join("apps");
    let app_dir = nested_parent.join("target");
    install_portable_tarball_into(&tar_path, "owner/repo", &app_dir, DEFAULT_EXTRACT_LIMITS)
        .unwrap();

    assert_eq!(std::fs::read(app_dir.join("safe.txt")).unwrap(), b"ok");
    assert!(!app_dir.join("hardlink_escape").exists());
    assert!(!nested_parent.join("escape1.txt").exists());
    assert!(!nested_parent.join("escape2.txt").exists());
    assert!(!nested_parent.join("win_escape.txt").exists());
    assert!(!base.path().join("escape1.txt").exists());
    assert!(!base.path().join("escape2.txt").exists());
}

#[test]
fn tar_multi_root_preserves_top_level_dirs_without_collision() {
    // 多顶层目录（bin/、lib/、etc/）不剥离首段，避免拍扁覆盖。
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("multi.tar");
    {
        let f = std::fs::File::create(&tar_path).unwrap();
        let mut tb = tar::Builder::new(f);
        #[cfg(windows)]
        append_tar_file(&mut tb, "bin/app.exe", b"program", 0o755);
        append_tar_file(&mut tb, "bin/app", b"binary", 0o755);
        append_tar_file(&mut tb, "bin/config", b"bin-cfg", 0o644);
        append_tar_file(&mut tb, "lib/foo.so", b"shared-lib", 0o644);
        append_tar_file(&mut tb, "etc/config", b"etc-cfg", 0o644);
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("multi-app");
    install_portable_tarball_into(&tar_path, "owner/app", &app_dir, DEFAULT_EXTRACT_LIMITS)
        .unwrap();

    assert_eq!(
        std::fs::read(app_dir.join("bin").join("app")).unwrap(),
        b"binary"
    );
    assert_eq!(
        std::fs::read(app_dir.join("bin").join("config")).unwrap(),
        b"bin-cfg"
    );
    assert_eq!(
        std::fs::read(app_dir.join("lib").join("foo.so")).unwrap(),
        b"shared-lib"
    );
    assert_eq!(
        std::fs::read(app_dir.join("etc").join("config")).unwrap(),
        b"etc-cfg"
    );
}

#[test]
fn tar_top_level_file_alongside_dir_does_not_strip_dir() {
    let dir = tempfile::tempdir().unwrap();
    let tar_path = dir.path().join("mixed.tar");
    {
        let f = std::fs::File::create(&tar_path).unwrap();
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "README.md", b"readme", 0o644);
        #[cfg(windows)]
        append_tar_file(&mut tb, "bin/tool.exe", b"program", 0o755);
        append_tar_file(&mut tb, "bin/tool", b"tool-bin", 0o755);
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("mixed-app");
    install_portable_tarball_into(&tar_path, "owner/tool", &app_dir, DEFAULT_EXTRACT_LIMITS)
        .unwrap();

    assert_eq!(std::fs::read(app_dir.join("README.md")).unwrap(), b"readme");
    assert_eq!(
        std::fs::read(app_dir.join("bin").join("tool")).unwrap(),
        b"tool-bin"
    );
}

#[test]
fn portable_zip_mid_upgrade_failure_preserves_existing_v1_files() {
    // 升级 ZIP 中途失败（即使先写同名文件再超限）不破坏或删除原有 v1 文件。
    let dir = tempfile::tempdir().unwrap();
    let v1_zip = dir.path().join("v1.zip");
    write_zip(
        &v1_zip,
        &[
            ("myapp/app.exe", b"v1-exe"),
            ("myapp/config.json", b"v1-config"),
            ("myapp/only_v1.txt", b"stay-intact"),
        ],
    );

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("owner-repo");
    install_portable_zip_into(&v1_zip, "MyApp", &app_dir, DEFAULT_EXTRACT_LIMITS).unwrap();

    let v2_bad_zip = dir.path().join("v2-bad.zip");
    write_zip(
        &v2_bad_zip,
        &[
            ("myapp/app.exe", b"v2-partial"),
            ("myapp/huge.bin", &[b'X'; 4096]),
        ],
    );

    let err = install_portable_zip_into(&v2_bad_zip, "MyApp", &app_dir, tiny_limits(512, 100))
        .expect_err("over-quota upgrade must fail");
    assert!(err.contains("已回滚"), "{err}");

    // 原有 v1 全部文件必须完好无损
    assert_eq!(std::fs::read(app_dir.join("app.exe")).unwrap(), b"v1-exe");
    assert_eq!(
        std::fs::read(app_dir.join("config.json")).unwrap(),
        b"v1-config"
    );
    assert_eq!(
        std::fs::read(app_dir.join("only_v1.txt")).unwrap(),
        b"stay-intact"
    );
    // 不得残留暂存/备份目录
    let siblings: Vec<_> = std::fs::read_dir(base.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(siblings, vec![std::ffi::OsString::from("owner-repo")]);
}

#[test]
fn portable_tar_mid_upgrade_failure_preserves_existing_v1_and_valid_upgrade_replaces_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let v1_tar = dir.path().join("v1.tar");
    {
        let f = std::fs::File::create(&v1_tar).unwrap();
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "myapp/MyApp.exe", b"v1", 0o755);
        append_tar_file(&mut tb, "myapp/data.txt", b"v1-data", 0o644);
        append_tar_file(&mut tb, "myapp/old.txt", b"v1-only", 0o644);
        tb.finish().unwrap();
    }

    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("owner-repo");
    install_portable_tarball_into(&v1_tar, "MyApp", &app_dir, DEFAULT_EXTRACT_LIMITS).unwrap();

    let v2_bad_tar = dir.path().join("v2-bad.tar");
    {
        let f = std::fs::File::create(&v2_bad_tar).unwrap();
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "myapp/data.txt", b"v2-partial", 0o644);
        append_tar_file(&mut tb, "myapp/bomb.bin", &[b'b'; 4096], 0o644);
        tb.finish().unwrap();
    }
    install_portable_tarball_into(&v2_bad_tar, "MyApp", &app_dir, tiny_limits(512, 100))
        .expect_err("over-quota tar upgrade must fail");

    assert_eq!(std::fs::read(app_dir.join("data.txt")).unwrap(), b"v1-data");
    assert_eq!(std::fs::read(app_dir.join("old.txt")).unwrap(), b"v1-only");

    // 合法 v2 升级应原子替换并清除旧版遗留文件与所有临时目录
    let v2_good_tar = dir.path().join("v2-good.tar");
    {
        let f = std::fs::File::create(&v2_good_tar).unwrap();
        let mut tb = tar::Builder::new(f);
        append_tar_file(&mut tb, "myapp/MyApp.exe", b"v2", 0o755);
        append_tar_file(&mut tb, "myapp/data.txt", b"v2-data", 0o644);
        tb.finish().unwrap();
    }
    install_portable_tarball_into(&v2_good_tar, "MyApp", &app_dir, DEFAULT_EXTRACT_LIMITS).unwrap();
    assert_eq!(std::fs::read(app_dir.join("data.txt")).unwrap(), b"v2-data");
    assert!(!app_dir.join("old.txt").exists());
    let siblings: Vec<_> = std::fs::read_dir(base.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(siblings.len(), 2);
    assert!(siblings.iter().any(|s| s == "owner-repo"));
    let recovery = siblings
        .iter()
        .find(|s| s.to_string_lossy().starts_with(".yezi-portable-recovery-"))
        .unwrap();
    assert_eq!(
        std::fs::read(base.path().join(recovery).join("previous/old.txt")).unwrap(),
        b"v1-only"
    );
}

#[test]
fn atomic_swap_dir_restores_v1_from_backup_when_commit_rename_fails() {
    let base = tempfile::tempdir().unwrap();
    let dest = base.path().join("owner-repo");
    let staged = base.path().join(".owner-repo.yezi-stage-test");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("app.txt"), b"v1-live").unwrap();
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join("app.txt"), b"v2-staged").unwrap();

    let mut step = 0usize;
    let err = atomic_swap_dir_with(&staged, &dest, |from, to| {
        step += 1;
        if step == 2 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "injected swap error",
            ));
        }
        std::fs::rename(from, to)
    })
    .expect_err("injected swap error must fail");

    assert!(err.contains("已恢复旧版本"), "{err}");
    assert_eq!(std::fs::read(dest.join("app.txt")).unwrap(), b"v1-live");
}

#[test]
fn portable_shortcut_label_prefers_app_name_over_app_id() {
    assert_eq!(
        portable_shortcut_label(Some("PicGo"), "molunerfinn/picgo"),
        "PicGo"
    );
    assert_eq!(
        portable_shortcut_label(Some("   "), "molunerfinn/picgo"),
        "molunerfinn/picgo"
    );
    assert_eq!(
        portable_shortcut_label(None, "molunerfinn/picgo"),
        "molunerfinn/picgo"
    );
}

#[test]
fn clean_portable_binary_name_strips_platform_arch_and_version_suffixes() {
    assert_eq!(clean_portable_binary_name("herdr-linux-aarch64"), "herdr");
    assert_eq!(clean_portable_binary_name("herdr-macos-x86_64"), "herdr");
    assert_eq!(
        clean_portable_binary_name("my-cli-v1.2.3-linux-x86_64"),
        "my-cli"
    );
    assert_eq!(
        clean_portable_binary_name("tool-x86_64-unknown-linux-musl"),
        "tool"
    );
    assert_eq!(clean_portable_binary_name("tool_darwin_arm64"), "tool");
    assert_eq!(clean_portable_binary_name("tool.linux.amd64"), "tool");
    assert_eq!(clean_portable_binary_name("herdr"), "herdr");
    assert_eq!(clean_portable_binary_name("tool-x64-linux"), "tool");
    assert_eq!(
        clean_portable_binary_name("tool-x86_64-pc-linux-gnu"),
        "tool"
    );
    assert_eq!(clean_portable_binary_name("tool-linux-static"), "tool");
    assert_eq!(clean_portable_binary_name("tool-macos-universal"), "tool");
    assert_eq!(
        clean_portable_binary_name("jbgit-v1.2.3-windows-amd64.exe"),
        "jbgit.exe"
    );
    assert_eq!(clean_portable_binary_name("yt-dlp_x86.exe"), "yt-dlp.exe");
    assert_eq!(
        clean_portable_binary_name("tool-x86_64-pc-windows-msvc.exe"),
        "tool.exe"
    );
}

#[test]
fn clean_portable_binary_name_keeps_ambiguous_words_that_belong_to_the_name() {
    assert_eq!(clean_portable_binary_name("foo-static"), "foo-static");
    assert_eq!(clean_portable_binary_name("x-mac"), "x-mac");
    assert_eq!(clean_portable_binary_name("tool-unknown"), "tool-unknown");
    assert_eq!(clean_portable_binary_name("my-pc"), "my-pc");
    assert_eq!(clean_portable_binary_name("foo-static-linux-amd64"), "foo");
}

#[test]
fn clean_portable_binary_name_handles_non_ascii_names_without_panic() {
    // `İ`（U+0130）的 Unicode 小写化会改变字节长度，后缀偏移必须仍落在字符边界上。
    assert_eq!(clean_portable_binary_name("İtool-linux-x86_64"), "İtool");
    assert_eq!(clean_portable_binary_name("工具-linux-arm64"), "工具");
    assert_eq!(clean_portable_binary_name("İİ-v1.2.3"), "İİ");
}

#[test]
fn install_portable_binary_into_copies_cleans_name_and_upgrades_atomically() {
    let dir = tempfile::tempdir().unwrap();
    let base = yezi_net::test_support::private_tempdir();
    let app_dir = base.path().join("owner-herdr");

    let (v1_name, v2_name, installed) = if cfg!(windows) {
        ("herdr-win64.exe", "herdr-v2.0.0-win64.exe", "herdr.exe")
    } else {
        ("herdr-linux-x86_64", "herdr-v2.0.0-linux-x86_64", "herdr")
    };
    let v1_src = dir.path().join(v1_name);
    std::fs::write(&v1_src, b"binary-v1").unwrap();
    install_portable_binary_into(&v1_src, "herdr", &app_dir).unwrap();
    assert_eq!(
        std::fs::read(app_dir.join(installed)).unwrap(),
        b"binary-v1"
    );

    // 覆盖升级（换名含版本号）应清理旧版并写入新二进制
    let v2_src = dir.path().join(v2_name);
    std::fs::write(&v2_src, b"binary-v2").unwrap();
    install_portable_binary_into(&v2_src, "herdr", &app_dir).unwrap();
    assert_eq!(
        std::fs::read(app_dir.join(installed)).unwrap(),
        b"binary-v2"
    );
}

// Inert AMD64 PE32+ with a single DLL import.
fn media_tool_pe(import: &str) -> Vec<u8> {
    let mut image = vec![0; 0x400];
    image[..2].copy_from_slice(b"MZ");
    image[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
    image[0x80..0x84].copy_from_slice(b"PE\0\0");
    for (offset, value) in [
        (0x84, 0x8664u16),
        (0x86, 1),
        (0x94, 240),
        (0x96, 0x22),
        (0x98, 0x20b),
        (0x98 + 68, 3),
    ] {
        image[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }
    image[0x98 + 24..0x98 + 32].copy_from_slice(&0x1_4000_0000u64.to_le_bytes());
    let section = 0x98 + 240;
    image[section..section + 5].copy_from_slice(b".text");
    for (offset, value) in [
        (0x98 + 16, 0x1000u32),
        (0x98 + 32, 0x1000),
        (0x98 + 36, 0x200),
        (0x98 + 56, 0x2000),
        (0x98 + 60, 0x200),
        (0x98 + 108, 16),
        (section + 8, 0x200),
        (section + 12, 0x1000),
        (section + 16, 0x200),
        (section + 20, 0x200),
        (section + 36, 0x60000020),
    ] {
        image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (offset, value) in [
        (0x98 + 120, 0x1080u32),
        (0x98 + 124, 40),
        (0x280, 0x10d0),
        (0x28c, 0x10b0),
        (0x290, 0x10d0),
    ] {
        image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    assert!(import.len() < 0x20);
    image[0x2b0..0x2b0 + import.len()].copy_from_slice(import.as_bytes());
    image
}

#[test]
fn single_file_pe_accepts_vc_redist_but_rejects_debug_and_lookalike_imports() {
    use super::super::single_file::validate_binary;
    use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("tool.exe");
    let windows = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    for import in [
        "VCRUNTIME140.dll",
        "vcruntime140_1.dll",
        "MSVCP140.DLL",
        "msvcp140_atomic_wait.dll",
        "concrt140.dll",
        "vcomp140.dll",
    ] {
        std::fs::write(&exe, media_tool_pe(import)).unwrap();
        validate_binary(&exe, windows).unwrap_or_else(|err| panic!("{import}: {err}"));
    }
    for import in [
        "vcruntime140d.dll",
        "msvcp140_private.dll",
        r"subdir\vcruntime140.dll",
    ] {
        std::fs::write(&exe, media_tool_pe(import)).unwrap();
        assert!(
            validate_binary(&exe, windows)
                .unwrap_err()
                .contains("非系统"),
            "{import}"
        );
    }
}

#[test]
fn strict_portable_pe_requires_a_matching_program_and_allows_a_private_dll() {
    use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
    let dir = yezi_net::test_support::private_tempdir();
    let target = dir.path().join("media");
    let archive = dir.path().join("fixture.zip");
    let windows = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let plain = media_tool_pe("private.dll");
    let mut installer = plain.clone();
    installer.extend_from_slice(b"NullsoftInst");
    let mut incorrect_machine = plain.clone();
    incorrect_machine[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
    let mut broken_layout = plain.clone();
    broken_layout[0x98 + 36..0x98 + 40].fill(0);
    let mut dll = plain.clone();
    dll[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());

    let install = || {
        install_portable_archive_entry(
            &archive,
            &super::super::AssetKind::PortableZip,
            "Media",
            "fixture/media",
            &target,
            DEFAULT_EXTRACT_LIMITS,
            StagingPolicy {
                host: windows,
                destination: DirectoryDestination::Fresh,
                journal: super::super::review::Previous::fixture(),
                validate: validate_staged_program,
                shortcuts: ShortcutPolicy::Never,
            },
        )
    };
    for invalid in [
        b"MZ".as_slice(),
        installer.as_slice(),
        incorrect_machine.as_slice(),
        broken_layout.as_slice(),
        dll.as_slice(),
    ] {
        write_zip(
            &archive,
            &[("Media.exe", invalid), ("private.dll", b"inert")],
        );
        assert!(install().is_err());
        assert!(!target.exists());
    }
    write_zip(
        &archive,
        &[
            ("Media.exe", &plain),
            ("readme.txt", b"ordinary release notes"),
        ],
    );
    assert!(install().unwrap_err().contains("private.dll"));
    assert!(!target.exists());
    let library = |import| {
        let mut file = media_tool_pe(import);
        file[0x96..0x98].copy_from_slice(&0x2022u16.to_le_bytes());
        file
    };
    let leaf = library("kernel32.dll");
    let middle = library("leaf.dll");
    let mut wrong = leaf.clone();
    wrong[0x84..0x86].copy_from_slice(&0xaa64u16.to_le_bytes());
    {
        // Non-built-in OS names are not assumed to be the bitness/type of the app.
        let sys = dir.path().join("system-libraries");
        std::fs::create_dir(&sys).unwrap();
        let exe = dir.path().join("Media.exe");
        let program = object::File::parse(plain.as_slice()).unwrap();
        let validate = || {
            super::super::single_file::windows_libraries::check_layout(&program, &exe, Some(&sys))
        };
        assert!(validate().is_err());
        for candidate in [&b"inert"[..], wrong.as_slice(), plain.as_slice()] {
            std::fs::write(sys.join("private.dll"), candidate).unwrap();
            assert!(validate().is_err());
        }
        std::fs::write(sys.join("private.dll"), &leaf).unwrap();
        validate().unwrap();
    }
    for rejected in [
        None,
        Some(&b"inert"[..]),
        Some(wrong.as_slice()),
        Some(plain.as_slice()),
    ] {
        let mut members = vec![
            ("Media.exe", plain.as_slice()),
            ("Private.DLL", middle.as_slice()),
        ];
        if let Some(file) = rejected {
            members.push(("LEAF.DLL", file));
        }
        write_zip(&archive, &members);
        assert!(install().unwrap_err().contains("leaf.dll"));
        assert!(!target.exists());
    }
    write_zip(
        &archive,
        &[
            ("Media.exe", &plain),
            ("Private.DLL", &middle),
            ("LEAF.DLL", &leaf),
        ],
    );
    let entry = install().unwrap();
    assert_eq!(std::fs::read(&entry.main).unwrap(), plain);
    assert_eq!(std::fs::read(target.join("Private.DLL")).unwrap(), middle);
    assert_eq!(std::fs::read(target.join("LEAF.DLL")).unwrap(), leaf);
    assert!(
        super::super::single_file::validate_binary(&entry.main, windows)
            .unwrap_err()
            .contains("非系统")
    );
}

#[test]
#[ignore = "python3 scripts/test-windows-portable-linker.py supplies real COFF linker products"]
fn linked_windows_release_layouts_preserve_both_private_dlls() {
    use yezi_assets::{DetectedArch as A, DetectedOs as O, TargetHost};
    let root = PathBuf::from(std::env::var_os("YEZI_TEST_COFF_RELEASES").unwrap());
    for (dir, arch, wrong) in [
        ("x86", A::X86, A::X86_64),
        ("x64", A::X86_64, A::Aarch64),
        ("arm64", A::Aarch64, A::X86_64),
    ] {
        let input = root.join(dir);
        let middle = std::fs::read(input.join("middle.dll")).unwrap();
        let leaf = std::fs::read(input.join("leaf.dll")).unwrap();
        for subsystem in ["console", "windows"] {
            let program = std::fs::read(input.join(format!("{subsystem}.exe"))).unwrap();
            let tmp = yezi_net::test_support::private_tempdir();
            let archive = tmp.path().join("Media.zip");
            let target = tmp.path().join("Media");
            let install = |arch| {
                install_portable_archive_entry(
                    &archive,
                    &super::super::AssetKind::PortableZip,
                    "Media",
                    "fixture/media",
                    &target,
                    DEFAULT_EXTRACT_LIMITS,
                    StagingPolicy {
                        host: TargetHost::new(O::Windows, arch),
                        destination: DirectoryDestination::Fresh,
                        journal: super::super::review::Previous::fixture(),
                        validate: validate_staged_program,
                        shortcuts: ShortcutPolicy::Never,
                    },
                )
            };
            write_zip(
                &archive,
                &[("Media.exe", &program), ("middle.dll", &middle)],
            );
            assert!(install(arch).unwrap_err().contains("leaf.dll"));
            assert!(!target.exists());
            write_zip(
                &archive,
                &[
                    ("Media.exe", &program),
                    ("middle.dll", &middle),
                    ("leaf.dll", &leaf),
                ],
            );
            assert!(install(wrong).is_err());
            assert!(!target.exists());
            assert_eq!(std::fs::read(install(arch).unwrap().main).unwrap(), program);
            assert_eq!(std::fs::read(target.join("leaf.dll")).unwrap(), leaf);
            assert_eq!(std::fs::read(target.join("middle.dll")).unwrap(), middle);
        }
    }
}

#[test]
fn zipped_windows_package_and_bundle_are_not_deployed_as_portable_executables() {
    let tmp = yezi_net::test_support::private_tempdir();
    let archive = tmp.path().join("Media.zip");
    let stage = tmp.path().join("stage");
    std::fs::create_dir(&stage).unwrap();
    let exe = media_tool_pe("kernel32.dll");
    for manifest in ["AppxManifest.xml", "AppxMetadata/AppxBundleManifest.xml"] {
        write_zip(
            &archive,
            &[
                ("Media.exe", &exe),
                ("[Content_Types].xml", b"<Types/>"),
                ("AppxBlockMap.xml", b"<BlockMap/>"),
                (manifest, b"<Package/>"),
            ],
        );
        let error = unpack_zip_to_staging(&archive, &stage, DEFAULT_EXTRACT_LIMITS).unwrap_err();
        assert!(error.contains("Windows 应用安装程序"), "{error}");
        assert!(stage.read_dir().unwrap().next().is_none());
    }
    write_zip(
        &archive,
        &[
            ("Media.exe", &exe),
            ("docs/AppxManifest.xml", b"<Package/>"),
        ],
    );
    unpack_zip_to_staging(&archive, &stage, DEFAULT_EXTRACT_LIMITS).unwrap();
    assert_eq!(std::fs::read(stage.join("Media.exe")).unwrap(), exe);
}
