use super::*;
use crate::installer::pe_sniff::{ExeInspection, InstallerSignature, PeSubsystem};
use crate::models::{InstalledApp, ReleaseAsset, VersionSource};
use crate::release_assets::{DetectedArch, DetectedOs, TargetHost};
use std::path::PathBuf;

fn mk_installed(app_id: &str, method: &str, path: &str) -> InstalledApp {
    InstalledApp {
        app_id: app_id.to_string(),
        app_name: app_id.rsplit('/').next().unwrap_or(app_id).to_string(),
        version: "1.0.0".to_string(),
        version_source: VersionSource::Auto,
        installed_at: 1_700_000_000,
        install_method: method.to_string(),
        install_scope: String::new(),
        install_path: path.to_string(),
        asset_name: "asset".to_string(),
        asset_sha256: "sha".to_string(),
        uninstall_command: None,
        icon: None,
        icon_bg: None,
    }
}

fn mk_asset(name: &str, os: &str, arch: &str, kind: &str) -> ReleaseAsset {
    ReleaseAsset {
        name: name.to_string(),
        download_url: format!("https://example.com/{name}"),
        size_bytes: 10_000_000,
        sha256: Some("abc".to_string()),
        os: os.to_string(),
        arch: arch.to_string(),
        kind: kind.to_string(),
        recommended: false,
    }
}

fn win_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        owned_portable_dirs: vec![PathBuf::from(
            r"C:\Users\u\AppData\Local\Programs\yezi-apps\owner-repo",
        )],
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
    }
}

fn mac_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        owned_portable_dirs: vec![PathBuf::from("/Users/u/Applications/yezi-apps/owner-repo")],
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
    }
}

fn linux_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        owned_portable_dirs: vec![PathBuf::from("/home/u/.local/bin/yezi-apps/owner-repo")],
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
    }
}

#[test]
fn windows_shared_bin_jbgit_bare_exe_updates_inplace_without_shortcut() {
    let ctx = win_ctx("owner/jbgit", "jbgit");
    let existing = mk_installed("owner/jbgit", "system_import", r"D:\bin\jbgit.exe");
    let layout = inspect_existing_layout(&existing, &ctx);
    assert_eq!(
        layout,
        InstalledLayout::ExternalSingleBinary {
            binary_path: PathBuf::from(r"D:\bin\jbgit.exe"),
            parent_is_shared: true,
        }
    );

    let asset = mk_asset(
        "jbgit-windows-amd64.exe",
        "windows",
        "x86_64",
        "portable_binary",
    );
    let inspection = ExeInspection {
        signature: InstallerSignature::None,
        subsystem: PeSubsystem::Cui,
        is_pe: true,
    };
    let disp = resolve_exe_disposition(
        &asset.name,
        &AssetKind::PortableBinary,
        &inspection,
        InstallMode::Update,
        &layout,
    );
    assert_eq!(disp, ExeDisposition::StandaloneBinary);

    let plan = build_install_plan(
        "owner/jbgit",
        InstallMode::Update,
        &layout,
        &asset,
        Some(disp),
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::InPlaceSingleBinary {
            target_file: PathBuf::from(r"D:\bin\jbgit.exe"),
            scope: InstallScope::ExternalInplace,
        }
    );
    assert_eq!(plan.target_scope, InstallScope::ExternalInplace);
}

#[test]
fn windows_shared_bin_jbgit_zip_uses_single_binary_from_archive() {
    let ctx = win_ctx("owner/jbgit", "jbgit");
    let existing = mk_installed("owner/jbgit", "system_import", r"D:\bin\jbgit.exe");
    let layout = inspect_existing_layout(&existing, &ctx);
    let asset = mk_asset("jbgit-win64.zip", "windows", "x86_64", "portable_zip");

    let plan = build_install_plan(
        "owner/jbgit",
        InstallMode::Update,
        &layout,
        &asset,
        None,
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::InPlaceSingleBinaryFromArchive {
            target_file: PathBuf::from(r"D:\bin\jbgit.exe"),
            archive_kind: AssetKind::PortableZip,
            scope: InstallScope::ExternalInplace,
        }
    );
}

#[test]
fn windows_dedicated_dir_updates_via_overlay_for_zip_and_inplace_for_bare_exe() {
    let ctx = win_ctx("owner/myapp", "myapp");
    let existing = mk_installed(
        "owner/myapp",
        "system_import",
        r"D:\PortableApps\MyApp\MyApp.exe",
    );
    let layout = inspect_existing_layout(&existing, &ctx);
    assert_eq!(
        layout,
        InstalledLayout::ExternalDedicatedDir {
            app_dir: PathBuf::from(r"D:\PortableApps\MyApp"),
            entry_path: PathBuf::from(r"D:\PortableApps\MyApp\MyApp.exe"),
        }
    );

    let zip_asset = mk_asset("MyApp-win64.zip", "windows", "x86_64", "portable_zip");
    let zip_plan = build_install_plan(
        "owner/myapp",
        InstallMode::Update,
        &layout,
        &zip_asset,
        None,
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        zip_plan.strategy,
        InstallStrategy::OverlayExternalDedicatedDir {
            target_dir: PathBuf::from(r"D:\PortableApps\MyApp"),
            existing_entry: PathBuf::from(r"D:\PortableApps\MyApp\MyApp.exe"),
            archive_kind: AssetKind::PortableZip,
        }
    );

    let exe_asset = mk_asset(
        "MyApp-windows-amd64.exe",
        "windows",
        "x86_64",
        "portable_binary",
    );
    let exe_plan = build_install_plan(
        "owner/myapp",
        InstallMode::Update,
        &layout,
        &exe_asset,
        Some(ExeDisposition::StandaloneBinary),
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        exe_plan.strategy,
        InstallStrategy::InPlaceSingleBinary {
            target_file: PathBuf::from(r"D:\PortableApps\MyApp\MyApp.exe"),
            scope: InstallScope::ExternalInplace,
        }
    );
}

#[test]
fn yezi_portable_dir_keeps_original_dir_even_if_setting_changed() {
    let mut ctx = win_ctx("owner/repo", "repo");
    // 模拟用户后来改了 portable_dir 设置，owned_portable_dirs 变成新路径
    ctx.owned_portable_dirs = vec![PathBuf::from(r"E:\NewPortable\owner-repo")];
    let mut existing = mk_installed(
        "owner/repo",
        "portable_zip",
        r"D:\OldPortable\yezi-apps\owner-repo\app.exe",
    );
    existing.install_scope = "yezi_portable".to_string();

    let layout = inspect_existing_layout(&existing, &ctx);
    assert_eq!(
        layout,
        InstalledLayout::YeziPortableDir {
            app_dir: PathBuf::from(r"D:\OldPortable\yezi-apps\owner-repo"),
            entry_path: PathBuf::from(r"D:\OldPortable\yezi-apps\owner-repo\app.exe"),
            kind_hint: Some(AssetKind::PortableZip),
        }
    );

    let zip_asset = mk_asset("repo-win64.zip", "windows", "x86_64", "portable_zip");
    let plan = build_install_plan(
        "owner/repo",
        InstallMode::Update,
        &layout,
        &zip_asset,
        None,
        ctx.host,
        None,
        Some(r"E:\NewPortable"),
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::YeziPortableDir {
            app_dir: PathBuf::from(r"D:\OldPortable\yezi-apps\owner-repo"),
            asset_kind: AssetKind::PortableZip,
            create_shortcut: false,
            is_upgrade: true,
        }
    );
}

#[test]
fn windows_setup_exe_with_signature_stays_external_installer_and_preserves_path() {
    let ctx = win_ctx("owner/motrix", "motrix");
    let mut existing = mk_installed(
        "owner/motrix",
        "setup_exe",
        r"C:\Program Files\Motrix\Motrix.exe",
    );
    existing.uninstall_command = Some(r#""C:\Program Files\Motrix\Uninstall.exe""#.to_string());
    let layout = inspect_existing_layout(&existing, &ctx);
    assert!(matches!(layout, InstalledLayout::SystemInstaller { .. }));

    let asset = mk_asset("Motrix-Setup.exe", "windows", "x86_64", "setup_exe");
    let inspection = ExeInspection {
        signature: InstallerSignature::Nsis,
        subsystem: PeSubsystem::Gui,
        is_pe: true,
    };
    let disp = resolve_exe_disposition(
        &asset.name,
        &AssetKind::SetupExe,
        &inspection,
        InstallMode::Update,
        &layout,
    );
    assert_eq!(disp, ExeDisposition::ExternalInstaller);

    let plan = build_install_plan(
        "owner/motrix",
        InstallMode::Update,
        &layout,
        &asset,
        Some(disp),
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::ExternalInstaller {
            kind: AssetKind::SetupExe,
            existing_install_path: Some(PathBuf::from(r"C:\Program Files\Motrix\Motrix.exe")),
            verify_static_version: true,
        }
    );
}

#[test]
fn external_package_managers_are_blocked_with_native_commands() {
    let wctx = win_ctx("owner/jbgit", "jbgit");
    let scoop_app = mk_installed(
        "owner/jbgit",
        "system_import",
        r"C:\Users\u\scoop\apps\jbgit\current\jbgit.exe",
    );
    let scoop_layout = inspect_existing_layout(&scoop_app, &wctx);
    let asset = mk_asset("jbgit.exe", "windows", "x86_64", "portable_binary");
    let err = build_install_plan(
        "owner/jbgit",
        InstallMode::Update,
        &scoop_layout,
        &asset,
        None,
        wctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap_err();
    assert_eq!(
        err,
        PlanError::BlockedByExternalPm {
            manager: ExternalPmKind::Scoop,
            suggested_command: "scoop update jbgit".to_string(),
        }
    );

    let mctx = mac_ctx("owner/jbgit", "jbgit");
    let brew_app = mk_installed(
        "owner/jbgit",
        "system_import",
        "/opt/homebrew/Cellar/jbgit/1.0/bin/jbgit",
    );
    let brew_layout = inspect_existing_layout(&brew_app, &mctx);
    let mac_asset = mk_asset("jbgit-darwin-arm64", "macos", "aarch64", "portable_binary");
    let err = build_install_plan(
        "owner/jbgit",
        InstallMode::Update,
        &brew_layout,
        &mac_asset,
        None,
        mctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap_err();
    assert_eq!(
        err,
        PlanError::BlockedByExternalPm {
            manager: ExternalPmKind::Homebrew,
            suggested_command: "brew upgrade jbgit".to_string(),
        }
    );
}

#[test]
fn macos_app_bundle_updates_inplace_in_user_applications() {
    let ctx = mac_ctx("owner/foo", "foo");
    let existing = mk_installed(
        "owner/foo",
        "system_import",
        "/Users/u/Applications/Foo.app",
    );
    let layout = inspect_existing_layout(&existing, &ctx);
    assert_eq!(
        layout,
        InstalledLayout::MacAppBundle {
            bundle_path: PathBuf::from("/Users/u/Applications/Foo.app"),
            parent_dir: PathBuf::from("/Users/u/Applications"),
            is_yezi_managed: false,
        }
    );

    let assets = vec![
        mk_asset("Foo.pkg", "macos", "aarch64", "pkg"),
        mk_asset("Foo.app.zip", "macos", "aarch64", "portable_zip"),
    ];
    let picked =
        select_asset_for_plan(&assets, "foo", ctx.host, InstallMode::Update, &layout, None)
            .unwrap();
    assert_eq!(picked.name, "Foo.app.zip");

    let plan = build_install_plan(
        "owner/foo",
        InstallMode::Update,
        &layout,
        picked,
        None,
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::MacAppBundleSwap {
            target_parent_dir: PathBuf::from("/Users/u/Applications"),
            existing_bundle: Some(PathBuf::from("/Users/u/Applications/Foo.app")),
            source_kind: AssetKind::PortableZip,
            scope: InstallScope::ExternalInplace,
        }
    );
}

#[test]
fn linux_appimage_and_local_bin_and_deb_rpm_affinity() {
    let ctx = linux_ctx("obsidian/obsidian", "obsidian");
    let appimage_existing = mk_installed(
        "obsidian/obsidian",
        "system_import",
        "/home/u/Applications/Obsidian.AppImage",
    );
    let ai_layout = inspect_existing_layout(&appimage_existing, &ctx);
    assert_eq!(
        ai_layout,
        InstalledLayout::LinuxAppImage {
            file_path: PathBuf::from("/home/u/Applications/Obsidian.AppImage"),
            is_yezi_managed: false,
        }
    );
    let ai_assets = vec![
        mk_asset("obsidian.deb", "linux", "x86_64", "deb"),
        mk_asset("Obsidian-1.7.0.AppImage", "linux", "x86_64", "appimage"),
    ];
    let picked = select_asset_for_plan(
        &ai_assets,
        "obsidian",
        ctx.host,
        InstallMode::Update,
        &ai_layout,
        None,
    )
    .unwrap();
    assert_eq!(picked.name, "Obsidian-1.7.0.AppImage");
    let ai_plan = build_install_plan(
        "obsidian/obsidian",
        InstallMode::Update,
        &ai_layout,
        picked,
        None,
        ctx.host,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(
        ai_plan.strategy,
        InstallStrategy::LinuxAppImagePlace {
            target_file: PathBuf::from("/home/u/Applications/Obsidian.AppImage"),
            scope: InstallScope::ExternalInplace,
            is_upgrade: true,
        }
    );

    // ~/.local/bin/jbgit -> bare binary or tar.gz
    let bin_ctx = linux_ctx("owner/jbgit", "jbgit");
    let bin_existing = mk_installed("owner/jbgit", "system_import", "/home/u/.local/bin/jbgit");
    let bin_layout = inspect_existing_layout(&bin_existing, &bin_ctx);
    assert_eq!(
        bin_layout,
        InstalledLayout::ExternalSingleBinary {
            binary_path: PathBuf::from("/home/u/.local/bin/jbgit"),
            parent_is_shared: true,
        }
    );

    // deb never jumps to AppImage; rpm never jumps to deb
    let deb_existing = mk_installed("owner/app", "deb", "/usr/bin/app");
    let deb_layout = inspect_existing_layout(&deb_existing, &ctx);
    let only_appimage = vec![mk_asset("app.AppImage", "linux", "x86_64", "appimage")];
    assert!(matches!(
        select_asset_for_plan(
            &only_appimage,
            "app",
            ctx.host,
            InstallMode::Update,
            &deb_layout,
            None,
        ),
        Err(PlanError::IncompatibleUpdateFormat { .. })
    ));

    let rpm_existing = mk_installed("owner/app", "rpm", "/usr/bin/app");
    let rpm_layout = inspect_existing_layout(&rpm_existing, &ctx);
    let only_deb = vec![mk_asset("app.deb", "linux", "x86_64", "deb")];
    assert!(matches!(
        select_asset_for_plan(
            &only_deb,
            "app",
            ctx.host,
            InstallMode::Update,
            &rpm_layout,
            None,
        ),
        Err(PlanError::IncompatibleUpdateFormat { .. })
    ));
}

#[test]
fn format_mismatch_fails_closed_for_external_single_binary_when_only_msi_available() {
    let ctx = win_ctx("owner/jbgit", "jbgit");
    let existing = mk_installed("owner/jbgit", "system_import", r"D:\bin\jbgit.exe");
    let layout = inspect_existing_layout(&existing, &ctx);
    let assets = vec![
        mk_asset("jbgit-1.2.msi", "windows", "x86_64", "msi"),
        mk_asset("jbgit-setup.exe", "windows", "x86_64", "setup_exe"),
    ];
    let err = select_asset_for_plan(
        &assets,
        "jbgit",
        ctx.host,
        InstallMode::Update,
        &layout,
        None,
    )
    .unwrap_err();
    assert!(matches!(err, PlanError::IncompatibleUpdateFormat { .. }));
}

#[test]
fn symlink_to_cellar_detected_and_shared_dir_disk_scan_detects_sibling_exes() {
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("custom_tools");
    std::fs::create_dir_all(&app_dir).unwrap();
    std::fs::write(app_dir.join("jbgit.exe"), b"v1").unwrap();
    std::fs::write(app_dir.join("rg.exe"), b"other").unwrap();

    assert!(is_shared_or_protected_dir(
        &app_dir,
        DetectedOs::Windows,
        &[],
        &["jbgit".to_string()],
    ));

    let pm = detect_external_pm(
        Path::new("/usr/local/bin/jbgit"),
        Some(Path::new("/opt/homebrew/Cellar/jbgit/1.0/bin/jbgit")),
    );
    assert_eq!(
        pm,
        Some((ExternalPmKind::Homebrew, Some("jbgit".to_string())))
    );
}
