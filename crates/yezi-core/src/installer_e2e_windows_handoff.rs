//! The OS handoff and registry observations are replaced; GitHub release parsing,
//! asset selection, hashing, PE detection, and on-disk commit are real.
use super::*;
use crate::installer::engine::{
    ExpectedProduct, ExternalEvidenceReader, ProductIdentity, ProgramEvidence,
};
use std::{fs, sync::Mutex};
use yezi_desktop::installer::pe_sniff::{inspect_exe_file, InstallerSignature, PeSubsystem};

const ID: &str = "e2eowner/e2eexttool";
const MSI_OLD: &str = "{11111111-1111-4111-8111-111111111111}";
const MSI_NEW: &str = "{22222222-2222-4222-8222-222222222222}";

struct Handoff {
    path: PathBuf,
    old: Vec<u8>,
    new: Vec<u8>,
    asset: Vec<u8>,
    kind: AssetKind,
    signature: InstallerSignature,
    seen: Option<PathBuf>,
}
static CURRENT: Mutex<Option<Handoff>> = Mutex::new(None);

fn portable_zip(entries: &[(&str, &[u8])], executable: Option<&str>) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        let mode = if Some(*name) == executable {
            0o755
        } else {
            0o644
        };
        zip.start_file(
            *name,
            zip::write::SimpleFileOptions::default().unix_permissions(mode),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn product() -> ProductIdentity {
    ProductIdentity {
        product: "lab-fixture".into(),
        publisher: "lab-fixture".into(),
        component: "Fixture".into(),
    }
}
fn product_observation(path: &Path) -> Option<ProgramEvidence> {
    let guard = CURRENT.lock().ok()?;
    let fixture = guard.as_ref()?;
    let bytes = fs::read(path).ok()?;
    if path != fixture.path {
        return None;
    }
    let (version, code) = if bytes == fixture.old {
        ("1.0.0", MSI_OLD)
    } else if bytes == fixture.new {
        ("2.0.0", MSI_NEW)
    } else {
        return None;
    };
    Some(ProgramEvidence {
        msi_registration: (fixture.kind == AssetKind::Msi).then(|| {
            serde_json::from_value(serde_json::json!({"scope":"user","code":code})).unwrap()
        }),
        rpm_instance: None,
        native_stamp: None,
        identity: product(),
        version: Some(version.into()),
    })
}
fn installer_observation(path: &Path, kind: &AssetKind) -> Option<ExpectedProduct> {
    if *kind != AssetKind::Msi {
        return None;
    }
    let guard = CURRENT.lock().ok()?;
    let fx = guard.as_ref()?;
    if fs::read(path).ok()? != fx.asset {
        return None;
    }
    let identity = product();
    Some(ExpectedProduct {
        product: identity.product,
        publisher: identity.publisher,
        msi_code: Some(MSI_NEW.into()),
        msi_related: vec![MSI_OLD.into()],
        native_stamp: None,
    })
}
fn run_handoff<'a>(
    path: &'a Path,
    kind: &'a AssetKind,
    id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = AppResult<()>> + Send + 'a>> {
    assert_eq!(id, ID);
    let mut guard = CURRENT.lock().unwrap();
    let fx = guard.as_mut().unwrap();
    assert!(fx.seen.is_none());
    assert_eq!(*kind, fx.kind);
    assert_eq!(fs::read(path).unwrap(), fx.asset);
    if *kind == AssetKind::SetupExe {
        let result = inspect_exe_file(path);
        assert!(result.is_pe);
        assert_eq!(result.subsystem, PeSubsystem::Gui);
        assert_eq!(result.signature, fx.signature);
    }
    fx.seen = Some(path.to_owned());
    // Controlled substitute for the system installer: change our own isolated
    // product only. Never run these files or touch a registry on Linux.
    fs::write(&fx.path, &fx.new).unwrap();
    Box::pin(async { Ok(()) })
}

#[tokio::test]
#[ignore = "scripts/test-windows-setup-lifecycle.py generates two actual PE versions and optional installers"]
async fn real_linked_windows_wizards_reach_only_the_expected_product_handoff() {
    let fixtures = PathBuf::from(std::env::var_os("YEZI_TEST_WINDOWS_SETUP").unwrap());
    let old = fs::read(fixtures.join("v1/x64/windows.exe")).unwrap();
    let new = fs::read(fixtures.join("v2/x64/windows.exe")).unwrap();
    assert_ne!(old, new, "fixtures must be two independent linker products");
    let mut cases = vec![
        (
            "Fixture-2.0.0-win-x64-Setup.exe",
            "gui",
            AssetKind::SetupExe,
            InstallerSignature::None,
        ),
        (
            "Fixture-2.0.0-NSIS-Setup.exe",
            "nsis",
            AssetKind::SetupExe,
            InstallerSignature::Nsis,
        ),
        (
            "Fixture-2.0.0-Inno-Setup.exe",
            "inno",
            AssetKind::SetupExe,
            InstallerSignature::Inno,
        ),
        (
            "Fixture-2.0.0-win-x64.msi",
            "msi",
            AssetKind::Msi,
            InstallerSignature::None,
        ),
    ];
    if fixtures.join("innosetup-6.5.4.exe").is_file() {
        cases.push((
            "Fixture-2.0.0-win-x86-Published-Inno-Setup.exe",
            "published-inno",
            AssetKind::SetupExe,
            InstallerSignature::Inno,
        ));
    }
    for (name, flavor, kind, signature) in cases {
        let raw = match flavor {
            "gui" => new.clone(),
            "nsis" => fs::read(fixtures.join("nsis.exe")).unwrap_or_else(|_| {
                let mut bytes = new.clone();
                bytes.extend_from_slice(b"NullsoftInst");
                bytes
            }),
            "inno" => fs::read(fixtures.join("inno.exe")).unwrap_or_else(|_| {
                let mut bytes = new.clone();
                bytes.extend_from_slice(b"Inno Setup Setup Data (6.2)");
                bytes
            }),
            "published-inno" => fs::read(fixtures.join("innosetup-6.5.4.exe")).unwrap(),
            "msi" => fs::read(fixtures.join("fixture.msi"))
                .unwrap_or_else(|_| b"isolated Windows Installer provider fixture".to_vec()),
            _ => unreachable!(),
        };
        for explicit in [false, true] {
            let scratch = yezi_net::test_support::private_tempdir();
            let (state, _, portable) = setup_state(scratch.path());
            let dir = scratch.path().join("Programs").join("Fixture");
            fs::create_dir_all(&dir).unwrap();
            let main = dir.join("E2eExtTool.exe");
            let adjacent = dir.join("user-data.txt");
            fs::write(&main, &old).unwrap();
            fs::write(&adjacent, b"untouched").unwrap();
            seed_installed(
                &state,
                InstalledApp {
                    app_id: ID.into(),
                    app_name: "E2eExtTool".into(),
                    version: "1.0.0".into(),
                    version_source: VersionSource::Auto,
                    installed_at: 1,
                    install_method: kind.as_str().into(),
                    install_scope: Some(InstallScope::SystemInstaller),
                    install_path: main.to_string_lossy().into_owned(),
                    asset_name: name.replacen("2.0.0", "1.0.0", 1),
                    asset_sha256: "0".repeat(64),
                    uninstall_command: None,
                    icon: None,
                    icon_bg: None,
                },
            );
            *CURRENT.lock().unwrap() = Some(Handoff {
                path: main.clone(),
                old: old.clone(),
                new: new.clone(),
                asset: raw.clone(),
                kind: kind.clone(),
                signature,
                seen: None,
            });
            let site = start_mock_github(MockReleaseSpec {
                tag_name: "2.0.0",
                assets: vec![(name, (raw.len() as u64).max(5_000_000), raw.clone(), true)],
            })
            .await;
            // The published Inno launcher is PE32. Exercise it on a projected
            // x64 Windows host that explicitly reported x86 compatibility.
            let host = if flavor == "published-inno" {
                win_host().with_confirmed_guest(DetectedArch::X86)
            } else {
                win_host()
            };
            let mut env = recording_env(host, run_handoff);
            env.external_evidence = ExternalEvidenceReader {
                #[cfg(target_os = "linux")]
                rpm_inventory: |_| None,
                installer: installer_observation,
                candidates: |_| Some(Vec::new()),
                program: product_observation,
                located: |_, _| None,
                version: |_| None,
            };
            let done = install_or_update_with_sources(
                None,
                &state,
                DetailSources {
                    github_api_base: Some(&site.base),
                    forge: None,
                },
                InstallRequest {
                    app_id: ID.into(),
                    mode: InstallMode::Update,
                    asset_name: explicit.then(|| name.to_owned()),
                    ..Default::default()
                },
                env,
            )
            .await
            .unwrap_or_else(|error| panic!("{flavor}, explicit={explicit}: {error}"));
            assert_eq!(done.version, "2.0.0");
            assert_eq!(done.install_scope, Some(InstallScope::SystemInstaller));
            assert_eq!(Path::new(&done.install_path), main);
            assert_eq!(done.install_method, kind.as_str());
            assert_eq!(fs::read(&main).unwrap(), new);
            assert_eq!(fs::read(&adjacent).unwrap(), b"untouched");
            assert!(!portable.exists());
            assert!(CURRENT.lock().unwrap().take().unwrap().seen.is_some());
            assert!(site
                .requests()
                .iter()
                .any(|r| r.contains(&format!("/dl/{name}"))));
            drop(state);
            let (reopened, _, _) = setup_state(scratch.path());
            let db = reopened.db().unwrap();
            assert_eq!(db.get_installed_app(ID).unwrap().unwrap().version, "2.0.0");
            assert!(db.installation(ID).unwrap().removal_grant.is_none());
        }
    }
}

#[tokio::test]
#[ignore = "scripts/test-windows-setup-lifecycle.py generates the actual PE files"]
async fn real_linked_windows_cui_and_private_dlls_are_deployed_without_system_handoff() {
    exercise_real_linked_windows_portable_forms(PeSubsystem::Cui).await;
}

#[tokio::test]
#[ignore = "scripts/test-windows-setup-lifecycle.py generates the actual PE files"]
async fn real_linked_windows_gui_portable_forms_keep_entry_directory_and_uninstall_boundary() {
    exercise_real_linked_windows_portable_forms(PeSubsystem::Gui).await;
}

async fn exercise_real_linked_windows_portable_forms(subsystem: PeSubsystem) {
    let fixtures = PathBuf::from(std::env::var_os("YEZI_TEST_WINDOWS_SETUP").unwrap());
    for (folder, arch, label) in [
        ("x86", DetectedArch::X86, "x86"),
        ("x64", DetectedArch::X86_64, "x86_64"),
        ("arm64", DetectedArch::Aarch64, "aarch64"),
    ] {
        let bins = fixtures.join("v1").join(folder);
        let target = TargetHost::new(DetectedOs::Windows, arch);
        let (standalone_name, linked_name) = if subsystem == PeSubsystem::Gui {
            ("standalone-gui.exe", "windows.exe")
        } else {
            ("standalone.exe", "console.exe")
        };
        let standalone = fs::read(bins.join(standalone_name)).unwrap();
        let tool = fs::read(bins.join(linked_name)).unwrap();
        let middle = fs::read(bins.join("middle.dll")).unwrap();
        let leaf = fs::read(bins.join("leaf.dll")).unwrap();
        let zip = make_zip_bytes(&[
            ("tools/tool.exe", &tool),
            ("tools/middle.dll", &middle),
            ("tools/leaf.dll", &leaf),
            ("tools/readme.txt", b"ordinary packaged resource"),
        ]);
        for (kind, data) in [("exe", standalone), ("zip", zip)] {
            // A portable edition marker, not an installer keyword, makes a
            // normal bare GUI build distinct from an ambiguous Setup asset.
            let suffix = if subsystem == PeSubsystem::Gui {
                "-portable"
            } else {
                ""
            };
            let name = format!("tool-1.0.0-windows-{label}{suffix}.{kind}");
            for explicit in [false, true] {
                let tmp = yezi_net::test_support::private_tempdir();
                let (state, _, _) = setup_state(tmp.path());
                let dir = tmp.path().join("用户 工具");
                fs::create_dir(&dir).unwrap();
                state
                    .db()
                    .unwrap()
                    .set_setting("portable_dir", &dir.to_string_lossy())
                    .unwrap();
                let adjacent = dir.join("settings.txt");
                fs::write(&adjacent, b"keep neighbor").unwrap();
                let site = start_mock_github(MockReleaseSpec {
                    tag_name: "1.0.0",
                    assets: vec![(&name, 5_000_000, data.clone(), true)],
                })
                .await;
                let installed = install_or_update_with_sources(
                    None,
                    &state,
                    DetailSources {
                        github_api_base: Some(&site.base),
                        forge: None,
                    },
                    InstallRequest {
                        app_id: "acme/tool".into(),
                        asset_name: explicit.then(|| name.clone()),
                        custom_install_dir: (kind == "exe")
                            .then(|| dir.to_string_lossy().into_owned()),
                        placement: if kind == "exe" {
                            InstallPlacement::Shared
                        } else {
                            InstallPlacement::Portable
                        },
                        ..Default::default()
                    },
                    recording_env(target, |_, _, _| {
                        panic!("portable code must never dispatch an installer")
                    }),
                )
                .await
                .unwrap_or_else(|error| panic!("{folder} {kind} explicit={explicit}: {error}"));
                let main = Path::new(&installed.install_path);
                assert_eq!(inspect_exe_file(main).subsystem, subsystem);
                assert_eq!(installed.install_scope, Some(InstallScope::YeziPortable));
                assert!(main.starts_with(&dir));
                let launch = crate::installer::managed::direct_executable_command(main);
                assert_eq!(launch.get_program(), main.as_os_str());
                assert_eq!(launch.get_current_dir(), main.parent());
                assert_eq!(launch.get_args().count(), 0);
                assert_eq!(fs::read(&adjacent).unwrap(), b"keep neighbor");
                if kind == "exe" {
                    assert_eq!(main, dir.join("tool.exe"));
                    assert_eq!(fs::read(main).unwrap(), data);
                } else {
                    let parent = main.parent().unwrap();
                    assert_eq!(fs::read(main).unwrap(), tool);
                    assert_eq!(fs::read(parent.join("middle.dll")).unwrap(), middle);
                    assert_eq!(fs::read(parent.join("leaf.dll")).unwrap(), leaf);
                    assert_eq!(
                        fs::read(parent.join("readme.txt")).unwrap(),
                        b"ordinary packaged resource"
                    );
                }
                assert!(site
                    .requests()
                    .iter()
                    .any(|r| r.contains(&format!("/dl/{name}"))));
                assert_eq!(installed.asset_name, name);
                if subsystem == PeSubsystem::Gui {
                    // Read-only preview goes through the public inventory facade.
                    // Linux cannot grant native PE single-file removal authority.
                    let preview = crate::services::uninstall_reviewed(
                        &Arc::new(state),
                        "acme/tool".into(),
                        None,
                        false,
                    )
                    .await;
                    if kind == "exe" {
                        let error = preview.unwrap_err();
                        assert!(
                            error.to_string().contains("程序系统或架构不匹配"),
                            "{error}"
                        );
                    } else {
                        assert!(
                            matches!(preview, Ok(crate::services::UninstallOutcome::Confirm { target, .. }) if Path::new(&target) == main)
                        );
                    }
                    assert!(main.is_file());
                    assert_eq!(fs::read(&adjacent).unwrap(), b"keep neighbor");
                }
            }
        }
    }
}

#[tokio::test]
#[ignore = "generate verified linked Windows and Darwin portable fixtures before running"]
async fn attested_guest_portable_release_preserves_architecture_of_the_entire_layout() {
    let windows = PathBuf::from(std::env::var_os("YEZI_TEST_WINDOWS_SETUP").unwrap());
    let mac = PathBuf::from(std::env::var_os("YEZI_TEST_MACHO_RELEASES").unwrap());
    for (os, cpu, guest, cpu_name, ext, release_os) in [
        (
            DetectedOs::Windows,
            DetectedArch::X86_64,
            DetectedArch::X86,
            "x86",
            ".exe",
            "windows",
        ),
        (
            DetectedOs::MacOS,
            DetectedArch::Aarch64,
            DetectedArch::X86_64,
            "x86_64",
            "",
            "macos",
        ),
    ] {
        let plain = TargetHost::new(os, cpu);
        let attested = plain.with_confirmed_guest(guest);
        let payloads = |i| {
            if os == DetectedOs::Windows {
                let base = windows.join(format!("v{i}"));
                let x86 = base.join("x86");
                (
                    fs::read(x86.join("standalone.exe")).unwrap(),
                    fs::read(x86.join("console.exe")).unwrap(),
                    vec![
                        ("middle.dll", fs::read(x86.join("middle.dll")).unwrap()),
                        ("leaf.dll", fs::read(x86.join("leaf.dll")).unwrap()),
                    ],
                    ("leaf.dll", fs::read(base.join("x64/leaf.dll")).unwrap()),
                )
            } else {
                let base = mac.join(format!("{i}.0.0"));
                let location = "lib-x86_64/libz048.dylib";
                (
                    fs::read(base.join("tool-x86_64")).unwrap(),
                    fs::read(base.join("private-x86_64")).unwrap(),
                    vec![(location, fs::read(base.join(location)).unwrap())],
                    (
                        location,
                        fs::read(base.join("lib-arm64/libz048.dylib")).unwrap(),
                    ),
                )
            }
        };
        for bundled in [false, true] {
            let tmp = yezi_net::test_support::private_tempdir();
            let custom = tmp.path().join("我的 工具");
            fs::create_dir(&custom).unwrap();
            let neighbor = custom.join("unchanged.txt");
            fs::write(&neighbor, b"user settings").unwrap();
            for (i, valid, host, succeeds) in [
                (1, true, attested, true),
                // The unobserved guest cannot plan an update of the external binary
                // or publish a bundled entry, even when the old program is intact.
                (2, true, plain, false),
                (2, false, attested, false),
                (2, true, attested, true),
            ] {
                if !valid && !bundled {
                    continue;
                }
                let (bare, linked, mut libs, wrong) = payloads(i);
                let entry = format!("tool{ext}");
                if !valid {
                    libs.iter_mut()
                        .find(|(name, _)| *name == wrong.0)
                        .unwrap()
                        .1 = wrong.1;
                }
                let file_name = format!(
                    "tool-{i}.0.0-{release_os}-{cpu_name}{}",
                    if bundled { ".zip" } else { ext }
                );
                let version = format!("{i}.0.0");
                let data = if bundled {
                    let mut assets = vec![(entry.as_str(), linked.as_slice())];
                    assets.extend(libs.iter().map(|(p, data)| (*p, data.as_slice())));
                    portable_zip(&assets, Some(&entry))
                } else {
                    bare.clone()
                };
                let site = start_mock_github(MockReleaseSpec {
                    tag_name: &version,
                    assets: vec![(&file_name, 5_000_000, data, true)],
                })
                .await;
                let (state, _, _) = setup_state(tmp.path());
                let installed_before = state.db().unwrap().get_installed_app("acme/tool").unwrap();
                let prior = installed_before
                    .as_ref()
                    .map(|item| fs::read(&item.install_path).unwrap());
                let result = install_or_update_with_sources(
                    None,
                    &state,
                    DetailSources {
                        github_api_base: Some(&site.base),
                        forge: None,
                    },
                    InstallRequest {
                        app_id: "acme/tool".into(),
                        mode: if i == 1 {
                            InstallMode::Install
                        } else {
                            InstallMode::Update
                        },
                        custom_install_dir: (!bundled && i == 1)
                            .then(|| custom.display().to_string()),
                        placement: if !bundled && i == 1 {
                            InstallPlacement::Shared
                        } else {
                            InstallPlacement::Portable
                        },
                        ..Default::default()
                    },
                    recording_env(host, |_, _, _| {
                        panic!("portable code must not dispatch a system installer")
                    }),
                )
                .await;
                let row = state
                    .db()
                    .unwrap()
                    .get_installed_app("acme/tool")
                    .unwrap()
                    .unwrap();
                if succeeds {
                    let new = result.unwrap_or_else(|e| panic!("{os:?} {bundled} {i}: {e}"));
                    assert_eq!(new.version, version);
                    assert_eq!(row.version, new.version);
                    let path = Path::new(&row.install_path);
                    if let Some(old) = installed_before {
                        assert_eq!(row.install_path, old.install_path);
                    }
                    if bundled {
                        assert_eq!(fs::read(path).unwrap(), linked);
                        for (name, bytes) in libs {
                            assert_eq!(fs::read(path.parent().unwrap().join(name)).unwrap(), bytes);
                        }
                    } else {
                        assert_eq!(path, custom.join(format!("tool{ext}")));
                        assert_eq!(fs::read(path).unwrap(), bare);
                    }
                } else {
                    assert!(
                        result.is_err(),
                        "{os:?} {bundled} {i}: unsupported deployment"
                    );
                    let old = installed_before.unwrap();
                    assert_eq!(row.version, old.version);
                    assert_eq!(row.asset_sha256, old.asset_sha256);
                    assert_eq!(fs::read(&old.install_path).unwrap(), prior.unwrap());
                    if bundled && host == attested {
                        assert!(site
                            .requests()
                            .iter()
                            .any(|r| r.contains(&format!("/dl/{file_name}"))));
                        // v1 really remains after v2's wrong runtime dependency.
                        let (_, _, original_libraries, _) = payloads(1);
                        for (name, bytes) in original_libraries {
                            assert_eq!(
                                fs::read(Path::new(&old.install_path).parent().unwrap().join(name))
                                    .unwrap(),
                                bytes
                            );
                        }
                    }
                }
                assert_eq!(fs::read(&neighbor).unwrap(), b"user settings");
            }
        }
    }
}

#[tokio::test]
#[ignore = "scripts/test-macos-portable-linux-fixture.py provides the linked Darwin files"]
async fn linked_macos_bare_and_private_dylib_releases_keep_their_separate_layouts() {
    let fixtures = PathBuf::from(std::env::var_os("YEZI_TEST_MACHO_RELEASES").unwrap());
    let target = TargetHost::new(DetectedOs::MacOS, DetectedArch::X86_64);
    for linked in [false, true] {
        let tmp = yezi_net::test_support::private_tempdir();
        let user_dir = tmp.path().join("我的 工具");
        fs::create_dir(&user_dir).unwrap();
        let neighbor = user_dir.join("system neighboring entry");
        fs::write(&neighbor, b"preserve").unwrap();
        let member = "tool";
        let mut original = None;
        for (i, version) in ["1.0.0", "2.0.0", "3.0.0"].into_iter().enumerate() {
            let group = fixtures.join(version);
            let program = fs::read(group.join(if linked {
                "private-x86_64"
            } else {
                "tool-x86_64"
            }))
            .unwrap();
            let library = fs::read(group.join("lib-x86_64/libz048.dylib")).unwrap();
            let name = format!(
                "tool-{version}-macos-x86_64{}",
                if linked { ".zip" } else { "" }
            );
            let archive = if linked {
                portable_zip(
                    &[
                        (member, &program),
                        ("lib-x86_64/libz048.dylib", &library),
                        ("readme.txt", b"private linked layout"),
                    ],
                    Some(member),
                )
            } else {
                program.clone()
            };
            if linked && i == 0 {
                let unusable = portable_zip(
                    &[(member, &program), ("lib-x86_64/libz048.dylib", &library)],
                    None,
                );
                let bad_site = start_mock_github(MockReleaseSpec {
                    tag_name: version,
                    assets: vec![(&name, 5_000_000, unusable, true)],
                })
                .await;
                let negative = yezi_net::test_support::private_tempdir();
                let (wrong, _, _) = setup_state(negative.path());
                let err = install_or_update_with_sources(
                    None,
                    &wrong,
                    DetailSources {
                        github_api_base: Some(&bad_site.base),
                        forge: None,
                    },
                    InstallRequest {
                        app_id: "acme/tool".into(),
                        ..Default::default()
                    },
                    recording_env(target, |_, _, _| {
                        panic!("wrong archive is not an installer")
                    }),
                )
                .await
                .unwrap_err();
                assert!(err.to_string().contains("未找到可确认的主程序"), "{err}");
                assert!(wrong
                    .db()
                    .unwrap()
                    .get_installed_app("acme/tool")
                    .unwrap()
                    .is_none());
            }
            let site = start_mock_github(MockReleaseSpec {
                tag_name: version,
                assets: vec![(&name, 5_000_000, archive, true)],
            })
            .await;
            let (state, _, _) = setup_state(tmp.path());
            let sources = DetailSources {
                github_api_base: Some(&site.base),
                forge: None,
            };
            let explicit = if i == 1 {
                // The picker can only return a name from the release it has
                // just refreshed. The prior SQLite detail is intentionally
                // still cached from v1 in this cross-restart fixture.
                let current = crate::repositories::detail_service::resolve_app_detail_revalidated(
                    &state,
                    sources,
                    "acme/tool",
                )
                .await
                .unwrap();
                assert_eq!(current.releases.len(), 1);
                assert_eq!(current.releases[0].name, name);
                Some(current.releases[0].name.clone())
            } else {
                None
            };
            let done = install_or_update_with_sources(
                None,
                &state,
                sources,
                InstallRequest {
                    app_id: "acme/tool".into(),
                    mode: if i == 0 {
                        InstallMode::Install
                    } else {
                        InstallMode::Update
                    },
                    asset_name: explicit,
                    custom_install_dir: (!linked && i == 0)
                        .then(|| user_dir.to_string_lossy().into_owned()),
                    placement: if !linked && i == 0 {
                        InstallPlacement::Shared
                    } else {
                        InstallPlacement::Portable
                    },
                    ..Default::default()
                },
                recording_env(target, |_, _, _| {
                    panic!("Mac portable forms must not dispatch installer")
                }),
            )
            .await
            .unwrap_or_else(|err| panic!("linked={linked} {version}: {err}"));
            let main = Path::new(&done.install_path);
            assert_eq!(done.version, version);
            assert_eq!(fs::read(main).unwrap(), program);
            assert_eq!(done.asset_name, name);
            assert!(site
                .requests()
                .iter()
                .any(|r| r.contains(&format!("/dl/{name}"))));
            if let Some(existing) = &original {
                assert_eq!(main, existing);
            }
            original = Some(main.to_owned());
            if linked {
                assert_eq!(
                    fs::read(main.parent().unwrap().join("lib-x86_64/libz048.dylib")).unwrap(),
                    library
                );
                assert_eq!(
                    fs::read(main.parent().unwrap().join("readme.txt")).unwrap(),
                    b"private linked layout"
                );
            } else {
                assert_eq!(main, user_dir.join("tool"));
            }
            assert_eq!(fs::read(&neighbor).unwrap(), b"preserve");
        }
    }
}

#[tokio::test]
#[ignore = "generate locally linked PE and Darwin releases before running"]
async fn linked_portable_directories_keep_complete_versions_and_recovery_after_reopen() {
    use crate::services::{uninstall_reviewed, UninstallOutcome};
    use std::os::unix::fs::PermissionsExt;
    const APP: &str = "acme/tool";
    const CONFIG: &str = "配置/user settings.txt";
    const SETUP: &str = "用户系统 配置";
    let win = PathBuf::from(std::env::var_os("YEZI_TEST_WINDOWS_DIR_RELEASES").unwrap());
    let mac = PathBuf::from(std::env::var_os("YEZI_TEST_MACHO_RELEASES").unwrap());
    for (os, platform, program) in [
        (DetectedOs::Windows, "windows", "tool.exe"),
        (DetectedOs::MacOS, "macos", "tool"),
    ] {
        let host = TargetHost::new(os, DetectedArch::X86_64);
        let files = |i| {
            let gen = if os == DetectedOs::Windows {
                win.join(format!("v{i}/x64"))
            } else {
                mac.join(format!("{i}.0.0"))
            };
            let authored = if os == DetectedOs::Windows {
                vec![
                    (program, "console.exe"),
                    ("middle.dll", "middle.dll"),
                    ("leaf.dll", "leaf.dll"),
                ]
            } else {
                vec![
                    (program, "private-x86_64"),
                    ("lib-x86_64/libz048.dylib", "lib-x86_64/libz048.dylib"),
                ]
            };
            authored
                .into_iter()
                .map(|(entry, p)| (entry, fs::read(gen.join(p)).unwrap()))
                .collect::<Vec<_>>()
        };
        for relative in files(1).iter().map(|(name, _)| *name) {
            let versions = (1..=3)
                .map(|i| {
                    files(i)
                        .into_iter()
                        .find(|(p, _)| *p == relative)
                        .unwrap()
                        .1
                })
                .collect::<std::collections::BTreeSet<_>>();
            assert_eq!(
                versions.len(),
                3,
                "{relative} must contain a different linked image in each release"
            );
        }
        let assert_complete = |path: &Path, i| {
            for (name, contents) in files(i) {
                assert_eq!(
                    fs::read(path.join(name)).unwrap(),
                    contents,
                    "{platform} {i} {name}"
                );
            }
            assert_eq!(
                fs::read(path.join(format!("resources/release-{i}.txt"))).unwrap(),
                i.to_string().as_bytes()
            );
            for previous_or_later in (1..=3).filter(|other| *other != i) {
                assert!(!path
                    .join(format!("resources/release-{previous_or_later}.txt"))
                    .exists());
            }
            assert_eq!(fs::read_to_string(path.join(CONFIG)).unwrap(), SETUP);
            assert_eq!(
                path.join(CONFIG).metadata().unwrap().permissions().mode() & 0o700,
                0o600
            );
        };
        for fail_last_write in [false, true] {
            let temp = yezi_net::test_support::private_tempdir();
            let parent = temp.path().join("我的 应用");
            fs::create_dir(&parent).unwrap();
            let neighbor = parent.join("user neighboring files");
            fs::write(&neighbor, b"leave alone").unwrap();
            let prepare = || {
                let (state, _, _) = setup_state(temp.path());
                state
                    .db()
                    .unwrap()
                    .set_setting("portable_dir", &parent.to_string_lossy())
                    .unwrap();
                Arc::new(state)
            };
            let mut location: Option<PathBuf> = None;
            let mut stale_preview: Option<(Arc<AppState>, String)> = None;
            for i in 1..=if fail_last_write { 2 } else { 3 } {
                let official = files(i);
                let data = i.to_string();
                let resource = format!("resources/release-{i}.txt");
                let mut entries = official
                    .iter()
                    .map(|(entry, raw)| (*entry, raw.as_slice()))
                    .collect::<Vec<_>>();
                entries.push((&resource, data.as_bytes()));
                let zip = portable_zip(&entries, Some(program));
                let version = format!("{i}.0.0");
                let asset = format!("tool-{version}-{platform}-x86_64.zip");
                let server = start_mock_github(MockReleaseSpec {
                    tag_name: &version,
                    assets: vec![(&asset, 5_000_000, zip, true)],
                })
                .await;
                let sources = DetailSources {
                    github_api_base: Some(&server.base),
                    forge: None,
                };
                let request = InstallRequest {
                    app_id: APP.into(),
                    mode: if i == 1 {
                        InstallMode::Install
                    } else {
                        InstallMode::Update
                    },
                    ..Default::default()
                };
                let env = || {
                    recording_env(host, |_, _, _| {
                        panic!("portable directory is not a system installer")
                    })
                };
                let state = stale_preview
                    .as_ref()
                    .map_or_else(prepare, |(state, _)| state.clone());
                if let Some(dir) = &location {
                    // Reopen SQLite independently even while keeping the session's
                    // old preview alive to test invalidation by the new generation.
                    let reopened = prepare();
                    let row = crate::services::get_installed_apps(&reopened)
                        .await
                        .unwrap()
                        .into_iter()
                        .find(|row| row.app_id == APP)
                        .unwrap();
                    assert_eq!(row.version, format!("{}.0.0", i - 1));
                    assert_eq!(Path::new(&row.install_path), dir.join(program));
                }
                if fail_last_write && i == 2 {
                    let dir = location.as_ref().unwrap();
                    let mode = parent.metadata().unwrap().permissions();
                    fs::set_permissions(&parent, fs::Permissions::from_mode(0o500)).unwrap();
                    let probe = parent.join(".fixture-permission-check");
                    if fs::write(&probe, b"effective permissions").is_err() {
                        let blocked = install_or_update_with_sources(
                            None,
                            &state,
                            sources,
                            request.clone(),
                            env(),
                        )
                        .await
                        .unwrap_err();
                        let reason = blocked.to_string();
                        assert!(
                            reason.contains("权限") || reason.contains("Permission denied"),
                            "{reason}"
                        );
                        assert_complete(dir, 1);
                        let row = state.db().unwrap().get_installed_app(APP).unwrap().unwrap();
                        assert_eq!(row.version, "1.0.0");
                    } else {
                        fs::remove_file(probe).unwrap();
                    }
                    fs::set_permissions(&parent, mode).unwrap();

                    let inst = state.db().unwrap().installation(APP).unwrap();
                    state.db().unwrap().conn().execute_batch(
                        "CREATE TEMP TRIGGER stop_fixture BEFORE UPDATE ON installed_apps BEGIN SELECT RAISE(ABORT,'fixture ledger unavailable'); END;"
                    ).unwrap();
                    let interrupted =
                        install_or_update_with_sources(None, &state, sources, request, env())
                            .await
                            .unwrap_err();
                    assert!(
                        interrupted
                            .to_string()
                            .contains("fixture ledger unavailable"),
                        "{interrupted}"
                    );
                    drop(state);
                    let reopened = prepare();
                    let row = reopened
                        .db()
                        .unwrap()
                        .get_installed_app(APP)
                        .unwrap()
                        .unwrap();
                    let current = reopened.db().unwrap().installation(APP).unwrap();
                    assert_eq!(row.version, "1.0.0");
                    assert_eq!(current.installation_id, inst.installation_id);
                    assert_eq!(current.generation, inst.generation);
                    let history =
                        crate::services::uninstall_history_page(&reopened, 0, 20).unwrap();
                    let recovery = history
                        .iter()
                        .find(|h| h.app_id == APP && h.status == "needs_review")
                        .unwrap();
                    assert_eq!(
                        recovery.installation_id.as_deref(),
                        Some(inst.installation_id.as_str())
                    );
                    assert_eq!(recovery.version.as_deref(), Some("1.0.0"));
                    assert!(!recovery.can_delete);
                    assert_complete(Path::new(recovery.backup.as_ref().unwrap()), 1);
                    // Publication happened before the durable DB write, so
                    // both complete versions survive with different dispositions,
                    // but the failed version is never displayed as confirmed.
                    assert_complete(dir, 2);
                    let apps = crate::services::get_installed_apps(&reopened)
                        .await
                        .unwrap();
                    assert!(apps
                        .iter()
                        .all(|row| row.app_id != APP || row.version == "1.0.0"));
                    assert_eq!(fs::read(&neighbor).unwrap(), b"leave alone");
                    continue;
                }
                let installed =
                    install_or_update_with_sources(None, &state, sources, request, env())
                        .await
                        .unwrap_or_else(|err| panic!("{platform} {version}: {err}"));
                assert_eq!(installed.version, version);
                assert_eq!(installed.install_scope, Some(InstallScope::YeziPortable));
                let exe = Path::new(&installed.install_path);
                let dir = exe.parent().unwrap();
                assert!(dir.starts_with(&parent));
                if let Some(old) = &location {
                    assert_eq!(old, dir);
                } else {
                    location = Some(dir.to_owned());
                    let config = dir.join(CONFIG);
                    fs::create_dir(config.parent().unwrap()).unwrap();
                    fs::write(&config, SETUP).unwrap();
                    fs::set_permissions(config, fs::Permissions::from_mode(0o600)).unwrap();
                }
                assert_complete(dir, i);
                let inst = state.db().unwrap().installation(APP).unwrap();
                assert_eq!(inst.ownership, "yezi");
                assert_eq!(inst.layout, "directory");
                if i == 2 && !fail_last_write {
                    let preview = uninstall_reviewed(&state, APP.into(), None, false)
                        .await
                        .unwrap();
                    let UninstallOutcome::Confirm {
                        token,
                        target,
                        version,
                        ..
                    } = preview
                    else {
                        panic!("complete managed directory must be eligible for a preview")
                    };
                    assert_eq!(version, "2.0.0");
                    assert_eq!(Path::new(&target), exe);
                    stale_preview = Some((state.clone(), token));
                    assert_complete(dir, i);
                } else if i == 3 {
                    let (_, token) = stale_preview.take().unwrap();
                    let denial = uninstall_reviewed(&state, APP.into(), Some(token), false)
                        .await
                        .unwrap_err();
                    assert!(denial.to_string().contains("请重新确认"), "{denial}");
                    assert!(matches!(
                        uninstall_reviewed(&state, APP.into(), None, false).await.unwrap(),
                        UninstallOutcome::Confirm { version, target, .. }
                            if version == "3.0.0" && Path::new(&target) == exe
                    ));
                    assert_complete(dir, i);
                }
                assert_eq!(fs::read(&neighbor).unwrap(), b"leave alone");
            }
            if !fail_last_write {
                let last = prepare();
                let row = crate::services::get_installed_apps(&last)
                    .await
                    .unwrap()
                    .into_iter()
                    .find(|row| row.app_id == APP)
                    .unwrap();
                assert_eq!(row.version, "3.0.0");
                assert_eq!(
                    Path::new(&row.install_path),
                    location.unwrap().join(program)
                );
            }
        }
    }
}
