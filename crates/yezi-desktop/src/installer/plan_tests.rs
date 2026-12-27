use super::*;
use crate::installer::pe_sniff::{ExeInspection, InstallerSignature, PeSubsystem};
use std::path::PathBuf;
use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
use yezi_model::models::{InstalledApp, ReleaseAsset, VersionSource};

fn mk_installed(app_id: &str, method: &str, path: &str) -> InstalledApp {
    InstalledApp {
        app_id: app_id.to_string(),
        app_name: app_id.rsplit('/').next().unwrap_or(app_id).to_string(),
        version: "1.0.0".to_string(),
        version_source: VersionSource::Auto,
        installed_at: 1_700_000_000,
        install_method: method.to_string(),
        install_scope: None,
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
        upstream_id: None,
        name: name.to_string(),
        download_url: format!("https://example.com/{name}"),
        size_bytes: 10_000_000,
        sha256: Some("abc".to_string()),
        os: os.to_string(),
        arch: arch.to_string(),
        kind: kind.to_string(),
        recommended: false,
        actions: None,
    }
}

fn win_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64),
        owned_portable_dirs: vec![PathBuf::from(
            r"C:\Users\u\AppData\Local\Programs\yezi-apps\owner-repo",
        )],
        shared_dir: PathBuf::new(),
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
        system_import_owner: None,
    }
}

fn mac_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64),
        owned_portable_dirs: vec![PathBuf::from("/Users/u/Applications/yezi-apps/owner-repo")],
        shared_dir: PathBuf::new(),
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
        system_import_owner: None,
    }
}

fn linux_ctx(app_id: &str, repo: &str) -> LayoutProbeContext {
    LayoutProbeContext {
        host: TargetHost::new(DetectedOs::Linux, DetectedArch::X86_64),
        owned_portable_dirs: vec![PathBuf::from("/home/u/.local/bin/yezi-apps/owner-repo")],
        shared_dir: PathBuf::new(),
        custom_scan_dirs: Vec::new(),
        app_tokens: vec![
            repo.to_ascii_lowercase(),
            app_id.replace('/', "").to_ascii_lowercase(),
        ],
        system_import_owner: None,
    }
}

#[test]
fn reimport_does_not_demote_a_manifest_backed_portable_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("owner-tool");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("tool.exe");
    std::fs::write(&path, b"fixture").unwrap();
    std::fs::write(
        dir.join(".yezi-manifest.json"),
        r#"{"schema":1,"app_id":"owner/tool","files":["tool.exe","lib.dll"]}"#,
    )
    .unwrap();
    let mut ctx = win_ctx("owner/tool", "tool");
    ctx.owned_portable_dirs = vec![dir];
    let mut legacy = mk_installed("owner/tool", "system_import", path.to_str().unwrap());
    legacy.install_scope = Some(InstallScope::ExternalInplace);
    assert!(matches!(
        inspect_existing_layout(&legacy, &ctx),
        InstalledLayout::YeziPortableDir { .. }
    ));
}

#[test]
fn linux_shared_directory_requires_the_same_case() {
    let mut ctx = linux_ctx("owner/tool", "tool");
    ctx.shared_dir = "/home/u/Mine".into();
    assert!(!ctx.is_shared_dir(Path::new("/home/u/mine")));
    assert!(ctx.is_shared_dir(Path::new("/home/u/Mine/")));
    let mut existing = mk_installed("owner/tool", "system_import", "/home/u/mine/tool.exe");
    existing.install_scope = Some(InstallScope::ExternalInplace);
    assert!(matches!(
        inspect_existing_layout(&existing, &ctx),
        InstalledLayout::ExternalDedicatedDir { .. }
    ));
}

#[test]
fn the_configured_shared_directory_is_shared_whatever_its_name() {
    let existing = mk_installed("owner/tool", "system_import", r"D:\mine\tool.exe");
    let mut ctx = win_ctx("owner/tool", "tool");
    assert_eq!(
        inspect_existing_layout(&existing, &ctx),
        InstalledLayout::ExternalDedicatedDir {
            app_dir: PathBuf::from(r"D:\mine"),
            entry_path: PathBuf::from(r"D:\mine\tool.exe"),
        }
    );
    ctx.shared_dir = PathBuf::from(r"d:\Mine\");
    assert_eq!(
        inspect_existing_layout(&existing, &ctx),
        InstalledLayout::ExternalSingleBinary {
            binary_path: PathBuf::from(r"D:\mine\tool.exe"),
            parent_is_shared: true,
        }
    );
    let mut imported = mk_installed("owner/tool", "system_import", r"D:\yezi-apps\mine\tool.exe");
    imported.install_scope = Some(InstallScope::ExternalInplace);
    ctx.shared_dir = PathBuf::from(r"D:\yezi-apps\mine");
    assert!(matches!(
        inspect_existing_layout(&imported, &ctx),
        InstalledLayout::ExternalSingleBinary { .. }
    ));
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

    let plan = build_install_plan(PlanInput {
        app_id: "owner/jbgit",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &asset,
        exe_disposition: Some(disp),
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::InPlaceSingleBinary {
            target_file: PathBuf::from(r"D:\bin\jbgit.exe"),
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

    let plan = build_install_plan(PlanInput {
        app_id: "owner/jbgit",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &asset,
        exe_disposition: None,
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::InPlaceSingleBinaryFromArchive {
            target_file: PathBuf::from(r"D:\bin\jbgit.exe"),
            archive_kind: AssetKind::PortableZip,
        }
    );
    assert_eq!(plan.target_scope, InstallScope::ExternalInplace);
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
    let zip_plan = build_install_plan(PlanInput {
        app_id: "owner/myapp",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &zip_asset,
        exe_disposition: None,
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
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
    let exe_plan = build_install_plan(PlanInput {
        app_id: "owner/myapp",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &exe_asset,
        exe_disposition: Some(ExeDisposition::StandaloneBinary),
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        exe_plan.strategy,
        InstallStrategy::InPlaceSingleBinary {
            target_file: PathBuf::from(r"D:\PortableApps\MyApp\MyApp.exe"),
        }
    );
    assert_eq!(exe_plan.target_scope, InstallScope::ExternalInplace);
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
    existing.install_scope = Some(InstallScope::YeziPortable);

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
    let plan = build_install_plan(PlanInput {
        app_id: "owner/repo",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &zip_asset,
        exe_disposition: None,
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: Some(r"E:\NewPortable"),
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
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
fn windows_system_updates_skip_uninstallers_and_paired_portables() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let layout = InstalledLayout::SystemInstaller {
        kind_hint: Some(AssetKind::SetupExe),
        install_path: PathBuf::from(r"C:\Program Files\Tool"),
        has_uninstaller: true,
    };
    for (other, expected) in [
        ("Tool-x64-Uninstaller.exe", "Tool-x64.exe"),
        ("Setup-Tool-x64.exe", "Setup-Tool-x64.exe"),
    ] {
        let mut assets = [other, "Tool-x64.exe"]
            .map(|name| mk_asset(name, "windows", "x86_64", "setup_exe"))
            .to_vec();
        yezi_assets::heal_release_assets_with_gate(
            &mut assets,
            "Tool",
            host,
            yezi_assets::SizeGate::Strict,
        );
        let selected = select_asset_for_plan(
            &assets,
            "Tool",
            host,
            InstallMode::Update,
            &layout,
            None,
            Some("Tool-x64.exe"),
        )
        .unwrap();
        assert_eq!(selected.name, expected);
    }
}

#[test]
fn drawio_single_file_update_uses_the_no_installer_exe() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::Aarch64);
    let plain = "draw.io-arm64-33.0.9-windows-arm64-no-installer.exe";
    let setup = "draw.io-arm64-33.0.9-windows-arm64-installer.exe";
    let mut assets = [plain, setup, "draw.io-33.0.9-windows.zip"]
        .map(|name| mk_asset(name, "windows", "aarch64", "setup_exe"))
        .to_vec();
    yezi_assets::heal_release_assets_with_gate(
        &mut assets,
        "drawio-desktop",
        host,
        yezi_assets::SizeGate::Strict,
    );
    let layout = InstalledLayout::ExternalSingleBinary {
        binary_path: PathBuf::from(r"D:\bin\draw.io.exe"),
        parent_is_shared: true,
    };
    let selected = select_asset_for_plan(
        &assets,
        "drawio-desktop",
        host,
        InstallMode::Update,
        &layout,
        None,
        Some("draw.io-arm64-33.0.8-windows-arm64-no-installer.exe"),
    )
    .unwrap();
    assert_eq!(selected.name, plain);
    assert_eq!(selected.kind, "portable_binary");
    assert!(assets.iter().any(|a| a.name == setup && a.recommended));
    let inspect = |signature| {
        resolve_exe_disposition(
            plain,
            &AssetKind::PortableBinary,
            &ExeInspection {
                signature,
                subsystem: PeSubsystem::Gui,
                is_pe: true,
            },
            InstallMode::Update,
            &layout,
        )
    };
    assert_eq!(
        inspect(InstallerSignature::None),
        ExeDisposition::StandaloneBinary
    );
    assert_eq!(
        inspect(InstallerSignature::Nsis),
        ExeDisposition::ExternalInstaller
    );
}

#[test]
fn paired_windows_gui_exes_follow_the_installed_format_and_pe_evidence() {
    let host = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
    let plain = "Argus_0.9.2_x64.exe";
    let setup = "Argus_0.9.2_x64-setup.exe";
    let mut assets = [plain, setup]
        .map(|name| mk_asset(name, "windows", "x86_64", "setup_exe"))
        .to_vec();
    yezi_assets::heal_release_assets_with_gate(
        &mut assets,
        "Argus",
        host,
        yezi_assets::SizeGate::Strict,
    );
    let update = |layout: &InstalledLayout| {
        select_asset_for_plan(
            &assets,
            "Argus",
            host,
            InstallMode::Update,
            layout,
            None,
            None,
        )
        .unwrap()
    };
    let installed = InstalledLayout::SystemInstaller {
        kind_hint: Some(AssetKind::SetupExe),
        install_path: PathBuf::from(r"C:\Program Files\Argus\Argus.exe"),
        has_uninstaller: true,
    };
    assert_eq!(update(&installed).name, setup);
    let portable = InstalledLayout::ExternalSingleBinary {
        binary_path: PathBuf::from(r"D:\bin\Argus.exe"),
        parent_is_shared: true,
    };
    let asset = update(&portable);
    assert_eq!(asset.name, plain);
    let disposition = |signature| {
        resolve_exe_disposition(
            &asset.name,
            &AssetKind::from_str_opt(&asset.kind).unwrap(),
            &ExeInspection {
                signature,
                subsystem: PeSubsystem::Gui,
                is_pe: true,
            },
            InstallMode::Install,
            &InstalledLayout::None,
        )
    };
    assert_eq!(
        disposition(InstallerSignature::None),
        ExeDisposition::StandaloneBinary
    );
    assert_eq!(
        disposition(InstallerSignature::Nsis),
        ExeDisposition::ExternalInstaller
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

    let plan = build_install_plan(PlanInput {
        app_id: "owner/motrix",
        mode: InstallMode::Update,
        layout: &layout,
        asset: &asset,
        exe_disposition: Some(disp),
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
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
    let err = build_install_plan(PlanInput {
        app_id: "owner/jbgit",
        mode: InstallMode::Update,
        layout: &scoop_layout,
        asset: &asset,
        exe_disposition: None,
        host: wctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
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
    let err = build_install_plan(PlanInput {
        app_id: "owner/jbgit",
        mode: InstallMode::Update,
        layout: &brew_layout,
        asset: &mac_asset,
        exe_disposition: None,
        host: mctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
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
fn uv_launchers_cannot_be_replaced_by_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tool.exe");
    std::fs::write(
        &path,
        br#"MZ...<assemblyIdentity name="uv.Trampoline" type="win32"/>"#,
    )
    .unwrap();
    let app = mk_installed("owner/tool", "system_import", path.to_str().unwrap());
    let layout = inspect_existing_layout(&app, &win_ctx("owner/tool", "tool"));
    assert!(matches!(
        pre_download_plan(&app.app_id, InstallMode::Update, &layout, false, true),
        Err(PlanError::BlockedByExternalPm {
            manager: ExternalPmKind::Uv,
            ..
        })
    ));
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
    let picked = select_asset_for_plan(
        &assets,
        "foo",
        ctx.host,
        InstallMode::Update,
        &layout,
        None,
        None,
    )
    .unwrap();
    assert_eq!(picked.name, "Foo.app.zip");

    let plan = build_install_plan(PlanInput {
        app_id: "owner/foo",
        mode: InstallMode::Update,
        layout: &layout,
        asset: picked,
        exe_disposition: None,
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        plan.strategy,
        InstallStrategy::MacAppBundleSwap {
            target_parent_dir: PathBuf::from("/Users/u/Applications"),
            existing_bundle: Some(PathBuf::from("/Users/u/Applications/Foo.app")),
            source_kind: AssetKind::PortableZip,
        }
    );
    assert_eq!(plan.target_scope, InstallScope::ExternalInplace);
}

#[test]
fn lifecycle_guard_appimage_rejects_exhausted_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let id = "acme/tool";
    let asset = mk_asset("tool.AppImage", "linux", "x86_64", "appimage");
    let plan = || {
        build_install_plan(PlanInput {
            app_id: id,
            mode: InstallMode::Install,
            layout: &InstalledLayout::None,
            asset: &asset,
            exe_disposition: None,
            host: linux_ctx(id, "tool").host,
            custom_install_dir: tmp.path().to_str(),
            portable_dir: None,
            default_macos_apps_dir: None,
            explicit_asset_selected: false,
        })
    };
    assert!(plan().is_ok());
    for name in yezi_model::path_utils::fresh_dir_names(id) {
        let dir = tmp.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("settings.ini"), b"user").unwrap();
    }
    assert!(plan().is_err());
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
        None,
    )
    .unwrap();
    assert_eq!(picked.name, "Obsidian-1.7.0.AppImage");
    let ai_plan = build_install_plan(PlanInput {
        app_id: "obsidian/obsidian",
        mode: InstallMode::Update,
        layout: &ai_layout,
        asset: picked,
        exe_disposition: None,
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        ai_plan.strategy,
        InstallStrategy::LinuxAppImagePlace {
            target_file: PathBuf::from("/home/u/Applications/Obsidian.AppImage"),
            is_upgrade: true,
        }
    );
    assert_eq!(ai_plan.target_scope, InstallScope::ExternalInplace);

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

#[test]
fn flatpak_exports_and_system_import_owner_and_macos_fallbacks() {
    assert_eq!(
        detect_external_pm(
            Path::new("/var/lib/flatpak/exports/bin/org.example.App"),
            None
        ),
        Some((ExternalPmKind::Flatpak, Some("org.example.App".to_string())))
    );
    assert_eq!(
        detect_external_pm(
            Path::new("/home/u/.local/share/flatpak/exports/bin/com.tool.Cli"),
            None
        ),
        Some((ExternalPmKind::Flatpak, Some("com.tool.Cli".to_string())))
    );

    let mut lin = linux_ctx("owner/debtool", "debtool");
    lin.system_import_owner = Some(Some(AssetKind::Deb));
    let imported = mk_installed("owner/debtool", "system_import", "/usr/bin/debtool");
    assert_eq!(
        inspect_existing_layout(&imported, &lin),
        InstalledLayout::SystemInstaller {
            kind_hint: Some(AssetKind::Deb),
            install_path: PathBuf::from("/usr/bin/debtool"),
            has_uninstaller: false,
        }
    );

    // macOS SystemInstaller(Pkg) falling back to DMG swaps the bundle instead of ExternalInstaller(Dmg)
    let mac = mac_ctx("owner/foo", "foo");
    let pkg_existing = mk_installed("owner/foo", "pkg", "/Applications/Foo.app");
    let pkg_layout = inspect_existing_layout(&pkg_existing, &mac);
    let dmg_asset = mk_asset("Foo-2.0.dmg", "macos", "aarch64", "dmg");
    let picked = select_asset_for_plan(
        std::slice::from_ref(&dmg_asset),
        "foo",
        mac.host,
        InstallMode::Update,
        &pkg_layout,
        None,
        None,
    )
    .unwrap();
    let dmg_plan = build_install_plan(PlanInput {
        app_id: "owner/foo",
        mode: InstallMode::Update,
        layout: &pkg_layout,
        asset: picked,
        exe_disposition: None,
        host: mac.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: Some(Path::new("/Applications")),
        explicit_asset_selected: false,
    })
    .unwrap();
    assert_eq!(
        dmg_plan.strategy,
        InstallStrategy::MacAppBundleSwap {
            target_parent_dir: PathBuf::from("/Applications"),
            existing_bundle: Some(PathBuf::from("/Applications/Foo.app")),
            source_kind: AssetKind::Dmg,
        }
    );

    // macOS fresh plain CLI .zip goes to YeziPortableDir, whereas .app.zip goes to MacAppBundleSwap
    let cli_zip = mk_asset("jbgit-darwin-arm64.zip", "macos", "aarch64", "portable_zip");
    let cli_plan = build_install_plan(PlanInput {
        app_id: "owner/jbgit",
        mode: InstallMode::Install,
        layout: &InstalledLayout::None,
        asset: &cli_zip,
        exe_disposition: None,
        host: mac.host,
        custom_install_dir: None,
        portable_dir: Some("/Users/u/Applications/yezi-apps"),
        default_macos_apps_dir: Some(Path::new("/Applications")),
        explicit_asset_selected: false,
    })
    .unwrap();
    assert!(matches!(
        cli_plan.strategy,
        InstallStrategy::YeziPortableDir { .. }
    ));

    let app_zip = mk_asset("Foo.app.zip", "macos", "aarch64", "portable_zip");
    let app_plan = build_install_plan(PlanInput {
        app_id: "owner/foo",
        mode: InstallMode::Install,
        layout: &InstalledLayout::None,
        asset: &app_zip,
        exe_disposition: None,
        host: mac.host,
        custom_install_dir: None,
        portable_dir: Some("/Users/u/Applications/yezi-apps"),
        default_macos_apps_dir: Some(Path::new("/Applications")),
        explicit_asset_selected: false,
    })
    .unwrap();
    assert!(matches!(
        app_plan.strategy,
        InstallStrategy::MacAppBundleSwap { .. }
    ));
}

#[test]
fn macos_application_preview_matches_the_bundle_plan_and_excludes_shared() {
    use crate::installer::{paths, InstallPlacement};
    let temp = tempfile::tempdir().unwrap();
    let parent = paths::canonical(temp.path()).unwrap().join("Applications");
    let chosen = parent.to_str().unwrap();
    for (name, kind) in [
        ("Foo.app.zip", "portable_zip"),
        ("Foo.app.tar.gz", "portable_tarball"),
    ] {
        let asset = mk_asset(name, "macos", "aarch64", kind);
        let preview = |placement| {
            paths::preview_install_dir(
                "owner/foo",
                placement,
                Some(chosen),
                Some("unused"),
                &(&asset).into(),
            )
            .unwrap()
        };
        assert_eq!(preview(InstallPlacement::Shared), None);
        let planned = build_install_plan(PlanInput {
            app_id: "owner/foo",
            mode: InstallMode::Install,
            layout: &InstalledLayout::None,
            asset: &asset,
            exe_disposition: None,
            host: mac_ctx("owner/foo", "foo").host,
            custom_install_dir: Some(chosen),
            portable_dir: Some("unused"),
            default_macos_apps_dir: Some(Path::new("/Applications")),
            explicit_asset_selected: true,
        })
        .unwrap();
        let InstallStrategy::MacAppBundleSwap {
            target_parent_dir, ..
        } = planned.strategy
        else {
            panic!("expected a bundle install for {name}");
        };
        assert_eq!(target_parent_dir, parent);
        assert_eq!(preview(InstallPlacement::Portable), Some(target_parent_dir));
        assert!(!parent.exists());
    }
}

#[test]
fn automatic_update_prefers_previous_build_line_without_filtering_on_it() {
    let ctx = win_ctx("owner/toolkit", "toolkit");
    let layout = InstalledLayout::SystemInstaller {
        kind_hint: Some(AssetKind::SetupExe),
        install_path: PathBuf::from(r"C:\Program Files\Foo\Foo.exe"),
        has_uninstaller: true,
    };
    let mut assets = vec![
        mk_asset("Bar-2.0-x64.exe", "windows", "x86_64", "setup_exe"),
        mk_asset("Foo-2.0-x64.exe", "windows", "x86_64", "setup_exe"),
    ];
    for _ in 0..2 {
        let pick = |previous| {
            select_asset_for_plan(
                &assets,
                "toolkit",
                ctx.host,
                InstallMode::Update,
                &layout,
                None,
                previous,
            )
            .unwrap()
            .name
            .clone()
        };
        assert_eq!(pick(Some("Foo-1.0-x64.exe")), "Foo-2.0-x64.exe");
        assert_eq!(pick(Some("Bar-1.0-x64.exe")), "Bar-2.0-x64.exe");
        // A renamed line or a placeholder never empties the candidates.
        assert_eq!(pick(Some("Legacy-Setup-1.0.exe")), "Bar-2.0-x64.exe");
        assert_eq!(pick(None), "Bar-2.0-x64.exe");
        assets.reverse();
    }
}

#[test]
fn explicit_update_choice_switches_family_on_this_os_and_refuses_other_os() {
    let ctx = win_ctx("owner/foo", "foo");
    let msi_layout = InstalledLayout::SystemInstaller {
        kind_hint: Some(AssetKind::Msi),
        install_path: PathBuf::from(r"C:\Program Files\Foo\Foo.exe"),
        has_uninstaller: true,
    };
    let assets = vec![
        mk_asset("Foo-2.0-x64.msi", "windows", "x86_64", "msi"),
        mk_asset("Foo-Setup-2.0-x64.exe", "windows", "x86_64", "setup_exe"),
        mk_asset("Foo-2.0-x64.zip", "windows", "x86_64", "portable_zip"),
        mk_asset("Foo-2.0.dmg", "macos", "aarch64", "dmg"),
    ];
    let explicit = |name, layout: &InstalledLayout| {
        select_asset_for_plan(
            &assets,
            "foo",
            ctx.host,
            InstallMode::Update,
            layout,
            Some(name),
            Some("Foo-1.0-x64.msi"),
        )
    };
    let setup = explicit("Foo-Setup-2.0-x64.exe", &msi_layout).unwrap();
    let plan = build_install_plan(PlanInput {
        app_id: "owner/foo",
        mode: InstallMode::Update,
        layout: &msi_layout,
        asset: setup,
        exe_disposition: Some(ExeDisposition::ExternalInstaller),
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: true,
    })
    .unwrap();
    assert_eq!(plan.mode, InstallMode::Update);
    assert!(matches!(
        plan.strategy,
        InstallStrategy::ExternalInstaller {
            kind: AssetKind::SetupExe,
            existing_install_path: Some(_),
            ..
        }
    ));

    // A portable directory switched to an installer becomes a fresh install.
    let portable = InstalledLayout::YeziPortableDir {
        app_dir: PathBuf::from(r"C:\Users\u\AppData\Local\Programs\yezi-apps\owner-foo"),
        entry_path: PathBuf::from(r"C:\Users\u\AppData\Local\Programs\yezi-apps\owner-foo\Foo.exe"),
        kind_hint: Some(AssetKind::PortableZip),
    };
    let setup = explicit("Foo-Setup-2.0-x64.exe", &portable).unwrap();
    let plan = build_install_plan(PlanInput {
        app_id: "owner/foo",
        mode: InstallMode::Update,
        layout: &portable,
        asset: setup,
        exe_disposition: Some(ExeDisposition::ExternalInstaller),
        host: ctx.host,
        custom_install_dir: None,
        portable_dir: None,
        default_macos_apps_dir: None,
        explicit_asset_selected: true,
    })
    .unwrap();
    assert_eq!(plan.mode, InstallMode::Install);
    assert!(matches!(
        plan.strategy,
        InstallStrategy::ExternalInstaller {
            existing_install_path: None,
            ..
        }
    ));
    // The same file chosen automatically still refuses to cross families.
    assert!(matches!(
        build_install_plan(PlanInput {
            app_id: "owner/foo",
            mode: InstallMode::Update,
            layout: &portable,
            asset: setup,
            exe_disposition: Some(ExeDisposition::ExternalInstaller),
            host: ctx.host,
            custom_install_dir: None,
            portable_dir: None,
            default_macos_apps_dir: None,
            explicit_asset_selected: false,
        }),
        Err(PlanError::IncompatibleUpdateFormat { .. })
    ));

    let err = explicit("Foo-2.0.dmg", &msi_layout).unwrap_err();
    let message = err.to_user_message();
    assert!(matches!(err, PlanError::NoCompatibleAsset(_)));
    assert!(message.contains("仅下载"), "{message}");
    assert!(!message.contains("未提供匹配当前操作系统"), "{message}");
}

#[test]
fn host_os_assets_never_report_a_missing_os_build() {
    let ctx = win_ctx("owner/foo", "foo");
    let layout = InstalledLayout::ExternalSingleBinary {
        binary_path: PathBuf::from(r"D:\bin\foo.exe"),
        parent_is_shared: true,
    };
    let arm_only = vec![mk_asset(
        "foo-2.0-arm64.exe",
        "windows",
        "aarch64",
        "portable_binary",
    )];
    let message = select_asset_for_plan(
        &arm_only,
        "foo",
        ctx.host,
        InstallMode::Update,
        &layout,
        None,
        None,
    )
    .unwrap_err()
    .to_user_message();
    assert!(!message.contains("未提供匹配当前操作系统"), "{message}");
    let mac_only = vec![mk_asset("foo-2.0.dmg", "macos", "aarch64", "dmg")];
    let message = select_asset_for_plan(
        &mac_only,
        "foo",
        ctx.host,
        InstallMode::Update,
        &layout,
        None,
        None,
    )
    .unwrap_err()
    .to_user_message();
    assert!(message.contains("未提供匹配当前操作系统"), "{message}");
}
