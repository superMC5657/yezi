use crate::bump::{
    plan_bump, resolve_next_version, update_cargo_lock, update_workspace_cargo_toml, BumpArgs,
};
use crate::bundle::{
    assemble_linux_appdir, assemble_macos_app_bundle, build_linux_deb, numeric_version_with_build,
    render_linux_desktop, render_macos_info_plist, verify_binary_channel, write_app_tar_gz,
    GPUI_CHANNEL_MARKER_PREFIX,
};
use crate::icons::{bake_icons, icon_dir, source_dir, DESKTOP_PNG_SPECS, ICO_SPECS};
use crate::latest_json::{
    build_manifest, manifest_filenames, normalize_tag_version, AssetInput, DownloadInput,
};
use crate::release::parse_github_repo_from_remote;
use crate::sign::sign_file;
use crate::workspace::{repo_root, ReleaseChannel, ReleaseChannelPackagingExt};
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use flate2::read::GzDecoder;
use resvg::usvg;
use std::io::Read;
use std::path::Path;
use tempfile::TempDir;

#[test]
fn icon_directories_keep_preview_separate_from_stable() {
    let root = Path::new("repo");
    for (channel, source, output) in [
        (ReleaseChannel::Stable, "assets/brand", "assets/brand/icons"),
        (
            ReleaseChannel::Preview,
            "assets/brand/preview",
            "assets/brand/icons/preview",
        ),
    ] {
        assert_eq!(source_dir(root, channel), root.join(source));
        assert_eq!(icon_dir(root, channel), root.join(output));
    }
}

#[test]
fn preview_sprout_preserves_stamp_geometry_and_ink_fade_in_both_cuts() {
    let root = repo_root().unwrap();
    let check_cut = |name: &str| {
        let read =
            |channel| std::fs::read_to_string(source_dir(&root, channel).join(name)).unwrap();
        let stable = read(ReleaseChannel::Stable);
        let preview = read(ReleaseChannel::Preview);
        let stable = usvg::roxmltree::Document::parse(&stable).unwrap();
        let preview = usvg::roxmltree::Document::parse(&preview).unwrap();
        let circles = |node: &usvg::roxmltree::Node<'_, '_>| node.has_tag_name("circle");
        let green: Vec<_> = stable.descendants().filter(circles).collect();
        let gray: Vec<_> = preview.descendants().filter(circles).collect();
        assert_eq!(green.len(), gray.len(), "{name} stamp count");

        let mut shades = std::collections::BTreeSet::new();
        let mut max_radius = 0.0_f32;
        for (i, (a, b)) in green.iter().zip(&gray).enumerate() {
            for attr in ["cx", "cy", "r"] {
                assert_eq!(
                    a.attribute(attr).unwrap(),
                    b.attribute(attr).unwrap(),
                    "{name} stamp {i} {attr}"
                );
            }
            max_radius = max_radius.max(b.attribute("r").unwrap().parse().unwrap());
            let rgb = |node: &usvg::roxmltree::Node<'_, '_>| {
                let fill = node.attribute("fill").unwrap().strip_prefix('#').unwrap();
                <[u8; 3] as hex::FromHex>::from_hex(fill).unwrap()
            };
            let [red, green, blue] = rgb(a);
            let [r, g, b] = rgb(b);
            assert!(green > red && green > blue, "{name} stable stamp {i}");
            assert!(r == g && g == b, "{name} preview stamp {i}");
            shades.insert(r);
            // Both palettes interpolate the same fade, rounded to 8-bit channels.
            let stable_fade = (f32::from(red) - 20.0) / (150.0 - 20.0);
            let preview_fade = (f32::from(r) - 12.0) / (188.0 - 12.0);
            assert!(
                (stable_fade - preview_fade).abs() < 0.01,
                "{name} ink fade at stamp {i}"
            );
        }
        assert!(shades.len() > 32, "{name} needs a gradual ink fade");
        (max_radius, *shades.last().unwrap())
    };
    let (master_radius, master_lightest) = check_cut("app-icon.svg");
    let (small_radius, small_lightest) = check_cut("app-icon-small.svg");
    assert!(
        small_radius > master_radius,
        "small strokes must be heavier"
    );
    assert!(
        small_lightest < master_lightest,
        "small strokes must stay darker"
    );
}

#[test]
fn icons_bake_matches_baseline_png_dimensions_and_ico_entry_order() {
    let root = repo_root().expect("repo root");
    let baseline_dir = root.join("assets/brand/icons");
    assert_eq!(root.join(crate::workspace::DESKTOP_ICONS_DIR), baseline_dir);
    let tmp = TempDir::new().expect("temp dir");

    bake_icons(&root.join("assets/brand"), tmp.path(), false).expect("bake icons");

    for spec in DESKTOP_PNG_SPECS {
        let generated = tmp.path().join(spec.filename);
        let baseline = baseline_dir.join(spec.filename);
        assert!(generated.is_file(), "missing generated {}", spec.filename);
        assert!(baseline.is_file(), "missing baseline {}", spec.filename);

        let (gw, gh) = read_png_dimensions(&generated);
        let (bw, bh) = read_png_dimensions(&baseline);
        assert_eq!((gw, gh), (spec.size, spec.size), "{}", spec.filename);
        assert_eq!((gw, gh), (bw, bh), "baseline parity {}", spec.filename);
    }

    let ico_file = std::fs::File::open(tmp.path().join("icon.ico")).expect("open icon.ico");
    let ico_dir = ico::IconDir::read(ico_file).expect("parse icon.ico");
    let expected_ico_sizes: Vec<(u32, u32)> = ICO_SPECS.iter().map(|&(px, _)| (px, px)).collect();
    let actual_ico_sizes: Vec<(u32, u32)> = ico_dir
        .entries()
        .iter()
        .map(|e| (e.width(), e.height()))
        .collect();
    assert_eq!(actual_ico_sizes, expected_ico_sizes);

    let icns_file = std::fs::File::open(tmp.path().join("icon.icns")).expect("open icon.icns");
    let family = icns::IconFamily::read(icns_file).expect("parse icon.icns");
    assert!(!family.elements.is_empty(), "icon.icns must not be empty");
}

#[test]
fn sign_produces_signature_verified_by_yezi_core_self_update() {
    let tmp = TempDir::new().expect("temp dir");
    let artifact = tmp.path().join("YeZi_0.2.4_x64-setup.exe");
    std::fs::write(&artifact, b"dummy installer payload bytes").expect("write artifact");

    // 1. Unencrypted base64 secret key
    let kp_unenc =
        minisign::KeyPair::generate_unencrypted_keypair().expect("generate unencrypted keypair");
    let pk_unenc_b64 = BASE64_STANDARD.encode(
        kp_unenc
            .pk
            .to_box()
            .expect("pk box")
            .into_string()
            .as_bytes(),
    );
    let sk_unenc_b64 = BASE64_STANDARD.encode(
        kp_unenc
            .sk
            .to_box(None)
            .expect("sk box")
            .into_string()
            .as_bytes(),
    );
    let sig_path = sign_file(&artifact, None, &sk_unenc_b64, None).expect("sign unencrypted");
    let sig_b64 = std::fs::read_to_string(&sig_path).expect("read .sig");
    yezi_core::self_update::verify_file(&artifact, &pk_unenc_b64, &sig_b64)
        .expect("yezi_core verify unencrypted");

    // 2. Encrypted base64 secret key with password
    let kp_enc = minisign::KeyPair::generate_encrypted_keypair(Some("s3cret-pass".to_string()))
        .expect("generate encrypted keypair");
    let pk_enc_b64 =
        BASE64_STANDARD.encode(kp_enc.pk.to_box().expect("pk box").into_string().as_bytes());
    let sk_enc_b64 = BASE64_STANDARD.encode(
        kp_enc
            .sk
            .to_box(None)
            .expect("sk box")
            .into_string()
            .as_bytes(),
    );
    let sig_enc_path = tmp.path().join("enc.sig");
    sign_file(
        &artifact,
        Some(&sig_enc_path),
        &sk_enc_b64,
        Some("s3cret-pass"),
    )
    .expect("sign encrypted");
    let sig_enc_b64 = std::fs::read_to_string(&sig_enc_path).expect("read enc .sig");
    yezi_core::self_update::verify_file(&artifact, &pk_enc_b64, &sig_enc_b64)
        .expect("yezi_core verify encrypted");
}

#[test]
fn macos_and_linux_bundles_share_deeplinks_with_separate_channel_identities() {
    let root = repo_root().expect("repo root");
    let tmp = TempDir::new().expect("temp dir");
    let dummy_bin = tmp.path().join("yezi-gpui");
    std::fs::write(&dummy_bin, b"#!/bin/sh\necho yezi-gpui\n").expect("write dummy bin");

    // macOS Info.plist & .app.tar.gz
    let plist_tpl =
        std::fs::read_to_string(root.join("packaging/macos/Info.plist")).expect("read plist");
    let preview_plist = render_macos_info_plist(&plist_tpl, "0.2.4", ReleaseChannel::Preview);
    assert!(preview_plist.contains("<string>com.yezi.app.preview</string>"));
    assert!(preview_plist.contains("<string>YeZi Preview</string>"));
    assert!(preview_plist.contains("<string>yezi-gpui</string>"));
    assert!(preview_plist.contains("CFBundleURLTypes"));
    assert!(preview_plist.contains("<string>yezi</string>"));

    let stable_plist = render_macos_info_plist(&plist_tpl, "0.2.4", ReleaseChannel::Stable);
    assert!(stable_plist.contains("<string>com.yezi.app</string>"));
    assert!(stable_plist.contains("<string>YeZi</string>"));
    assert!(stable_plist.contains("CFBundleURLTypes"));
    assert!(stable_plist.contains("<string>yezi-gpui</string>"));
    assert!(stable_plist.contains("<string>yezi</string>"));

    let app_dir = tmp.path().join("YeZi.app");
    assemble_macos_app_bundle(
        &app_dir,
        &dummy_bin,
        &root.join("assets/brand/icons/icon.icns"),
        &plist_tpl,
        "0.2.4",
        ReleaseChannel::Stable,
    )
    .expect("assemble .app");
    assert!(app_dir.join("Contents/MacOS/yezi-gpui").is_file());
    assert!(app_dir.join("Contents/Resources/icon.icns").is_file());
    let plugins: Vec<_> = std::fs::read_dir(root.join("assets/plugins"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(plugins.len(), 3);
    for f in &plugins {
        assert_eq!(
            std::fs::read(app_dir.join("Contents/Resources/plugins").join(f)).unwrap(),
            std::fs::read(root.join("assets/plugins").join(f)).unwrap()
        );
    }
    assert!(app_dir.join("Contents/Info.plist").is_file());

    let tar_gz = tmp.path().join("YeZi_0.2.4_aarch64.app.tar.gz");
    write_app_tar_gz(&app_dir, &tar_gz).expect("write .app.tar.gz");
    assert!(tar_gz.is_file());
    let f = std::fs::File::open(&tar_gz).expect("open tar.gz");
    let mut ar = tar::Archive::new(GzDecoder::new(f));
    let paths: Vec<String> = ar
        .entries()
        .expect("entries")
        .map(|e| {
            e.expect("entry")
                .path()
                .expect("path")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert!(paths
        .iter()
        .any(|p| p == "YeZi.app/Contents/MacOS/yezi-gpui"));
    assert!(paths.iter().any(|p| p == "YeZi.app/Contents/Info.plist"));
    for f in &plugins {
        assert!(paths.contains(&format!(
            "YeZi.app/Contents/Resources/plugins/{}",
            f.to_string_lossy()
        )));
    }

    // Linux desktop + AppDir + .deb
    let desktop_tpl =
        std::fs::read_to_string(root.join("packaging/linux/yezi.desktop")).expect("read desktop");
    let preview_desktop = render_linux_desktop(&desktop_tpl, ReleaseChannel::Preview);
    assert!(preview_desktop.contains("MimeType=x-scheme-handler/yezi;"));
    assert!(preview_desktop.contains("Name=YeZi Preview"));
    assert!(preview_desktop.contains("Icon=yezi-preview"));
    assert!(preview_desktop.contains("Exec=yezi-gpui-preview %u"));
    let stable_desktop = render_linux_desktop(&desktop_tpl, ReleaseChannel::Stable);
    assert!(stable_desktop.contains("MimeType=x-scheme-handler/yezi;"));
    assert!(stable_desktop.contains("Name=YeZi"));
    assert!(stable_desktop.contains("Icon=yezi"));
    assert!(stable_desktop.contains("Exec=yezi-gpui %u"));

    let preview_appdir = tmp.path().join("YeZi-Preview.AppDir");
    assemble_linux_appdir(
        &root,
        &dummy_bin,
        &preview_desktop,
        ReleaseChannel::Preview,
        &preview_appdir,
    )
    .expect("assemble preview AppDir");
    assert!(preview_appdir
        .join("usr/share/applications/YeZi-Preview.desktop")
        .is_file());
    assert_eq!(
        std::fs::read(preview_appdir.join("yezi-preview.png")).unwrap(),
        std::fs::read(root.join("assets/brand/icons/preview/128x128@2x.png")).unwrap()
    );
    assert!(preview_appdir.join("usr/bin/yezi-gpui-preview").is_file());
    for f in &plugins {
        assert!(preview_appdir
            .join("usr/lib/yezi-gpui-preview/plugins")
            .join(f)
            .is_file());
    }
    assert!(!preview_appdir.join("usr/bin/yezi-gpui").exists());
    let preview_apprun =
        std::fs::read_to_string(preview_appdir.join("AppRun")).expect("read preview AppRun");
    assert!(preview_apprun.contains("usr/bin/yezi-gpui-preview"));

    let appdir = tmp.path().join("YeZi.AppDir");
    assemble_linux_appdir(
        &root,
        &dummy_bin,
        &stable_desktop,
        ReleaseChannel::Stable,
        &appdir,
    )
    .expect("assemble AppDir");
    assert!(appdir.join("AppRun").is_file());
    assert!(appdir.join("usr/bin/yezi-gpui").is_file());
    assert!(appdir.join("usr/share/applications/YeZi.desktop").is_file());

    let guard = tmp.path().join("yezi-deb-guard");
    std::fs::write(&guard, b"synthetic guard").unwrap();
    let preview_deb_path = tmp.path().join("YeZi-Preview_0.2.4_amd64.deb");
    build_linux_deb(
        &root,
        &dummy_bin,
        &guard,
        &preview_desktop,
        "0.2.4",
        ReleaseChannel::Preview,
        &preview_deb_path,
    )
    .expect("build preview deb");
    let preview_deb = std::fs::read(&preview_deb_path).expect("read preview deb");
    assert!(preview_deb.starts_with(b"!<arch>\n"));
    let preview_data = deb_data_paths(&preview_deb);
    for f in &plugins {
        assert!(preview_data.contains(&format!(
            "usr/lib/yezi-gpui-preview/plugins/{}",
            f.to_string_lossy()
        )));
    }
    assert!(preview_data
        .iter()
        .any(|p| p == "usr/libexec/yezi-deb-guard-preview"));
    assert!(preview_data
        .iter()
        .any(|p| p == "usr/bin/yezi-gpui-preview"));
    assert!(!preview_data.iter().any(|p| p == "usr/bin/yezi-gpui"));

    let deb_path = tmp.path().join("YeZi_0.2.4_amd64.deb");
    build_linux_deb(
        &root,
        &dummy_bin,
        &guard,
        &stable_desktop,
        "0.2.4",
        ReleaseChannel::Stable,
        &deb_path,
    )
    .expect("build deb");
    let deb_bytes = std::fs::read(&deb_path).expect("read deb");
    assert!(deb_bytes.starts_with(b"!<arch>\n"));
    let deb_text = String::from_utf8_lossy(&deb_bytes);
    assert!(deb_text.contains("debian-binary"));
    assert!(deb_text.contains("control.tar.gz"));
    assert!(deb_text.contains("data.tar.gz"));
    let stable_data = deb_data_paths(&deb_bytes);
    for name in ["NOTICE", "LICENSE", "LICENSE-APACHE"] {
        assert!(paths.contains(&format!("YeZi.app/Contents/Resources/{name}")));
        for (channel, dir, data) in [
            (ReleaseChannel::Stable, &appdir, &stable_data),
            (ReleaseChannel::Preview, &preview_appdir, &preview_data),
        ] {
            let file = format!("usr/share/doc/{}/{name}", channel.deb_package_name());
            assert!(dir.join(&file).is_file());
            assert!(data.contains(&file));
        }
    }
    assert!(stable_data
        .iter()
        .any(|p| p == "usr/libexec/yezi-deb-guard"));
    assert!(stable_data.iter().any(|p| p == "usr/bin/yezi-gpui"));
    assert!(
        preview_data.iter().all(|p| !stable_data.contains(p)),
        "preview and stable .deb must not share any installed path"
    );

    assert_eq!(numeric_version_with_build("0.2.4-preview.1"), "0.2.4.0");
}

#[test]
fn packaging_uses_only_numeric_components_for_short_versions() {
    for version in ["1.2.3+build.5", "1.2.3-beta.2+build.05"] {
        assert_eq!(numeric_version_with_build(version), "1.2.3.0");
        assert_eq!(
            render_macos_info_plist(
                "@SHORT_VERSION@ / @VERSION@",
                version,
                ReleaseChannel::Preview
            ),
            format!("1.2.3 / {version}")
        );
    }
}

#[test]
fn verify_binary_channel_enforces_compile_time_marker_parity() {
    let tmp = TempDir::new().expect("temp dir");

    let preview_bin = tmp.path().join("yezi-gpui-preview");
    std::fs::write(
        &preview_bin,
        b"\x7fELF...YEZI_GPUI_BUILD_CHANNEL=preview\0...",
    )
    .unwrap();
    verify_binary_channel(&preview_bin, ReleaseChannel::Preview).expect("preview matches");
    let err = verify_binary_channel(&preview_bin, ReleaseChannel::Stable)
        .expect_err("preview must not pass stable check");
    assert!(err.to_string().contains("compiled for channel 'preview'"));

    let stable_bin = tmp.path().join("yezi-gpui-stable");
    std::fs::write(&stable_bin, b"MZ...YEZI_GPUI_BUILD_CHANNEL=stable\0...").unwrap();
    verify_binary_channel(&stable_bin, ReleaseChannel::Stable).expect("stable matches");
    let err = verify_binary_channel(&stable_bin, ReleaseChannel::Preview)
        .expect_err("stable must not pass preview check");
    assert!(err.to_string().contains("compiled for channel 'stable'"));

    let unmarked_bin = tmp.path().join("yezi-gpui-unmarked");
    std::fs::write(&unmarked_bin, b"raw-binary-without-marker").unwrap();
    let err = verify_binary_channel(&unmarked_bin, ReleaseChannel::Preview)
        .expect_err("unmarked binary must be rejected");
    assert!(err.to_string().contains("missing YEZI_GPUI_BUILD_CHANNEL"));

    let ambiguous_bin = tmp.path().join("yezi-gpui-ambiguous");
    std::fs::write(
        &ambiguous_bin,
        b"YEZI_GPUI_BUILD_CHANNEL=preview|YEZI_GPUI_BUILD_CHANNEL=stable",
    )
    .unwrap();
    verify_binary_channel(&ambiguous_bin, ReleaseChannel::Preview)
        .expect_err("ambiguous markers must be rejected");
}

#[test]
fn latest_json_matches_baseline_node_schema_and_channel_filenames() {
    assert_eq!(
        manifest_filenames(ReleaseChannel::Preview),
        ("latest-preview.json", "latest-preview-cn.json")
    );
    assert_eq!(
        manifest_filenames(ReleaseChannel::Stable),
        ("latest.json", "latest-cn.json")
    );
    assert_eq!(normalize_tag_version("gpui-v0.2.4"), "0.2.4");
    assert_eq!(normalize_tag_version("v0.2.4"), "0.2.4");

    let tmp = TempDir::new().expect("temp dir");
    #[derive(serde::Deserialize)]
    struct Fixture {
        files: Vec<(String, String, String, String)>,
        assets: Vec<AssetInput>,
        downloads: Vec<DownloadInput>,
        windows: serde_json::Value,
    }
    let Fixture {
        files,
        assets,
        downloads,
        windows,
    } = serde_json::from_str(include_str!("../../tests/fixtures/latest-json.json")).unwrap();
    for (dir, file, content, sig) in files {
        let sub = tmp.path().join(dir);
        std::fs::create_dir_all(&sub).expect("mkdir");
        std::fs::write(sub.join(&file), content).expect("write bin");
        if !sig.is_empty() {
            std::fs::write(sub.join(format!("{file}.sig")), format!("{sig}\n")).expect("write sig");
        }
    }

    let manifest = build_manifest(
        "YeZi",
        "superMC5657/yezi",
        "v0.2.4",
        &assets,
        &downloads,
        tmp.path(),
        "",
        true,
        "2026-12-06T03:04:12.982Z",
    )
    .expect("build direct manifest");
    assert_eq!(manifest.version, "0.2.4");
    assert_eq!(manifest.notes, "YeZi v0.2.4");
    assert_eq!(manifest.platforms.len(), 6);
    let win = &manifest.platforms["windows-x86_64"];
    assert_eq!(serde_json::to_value(win).unwrap(), windows);
    assert_eq!(manifest.downloads.as_ref().map(|d| d.len()), Some(5));

    // Also parse via yezi_core::self_update::UpdateManifest to verify runtime compatibility
    let json_text = serde_json::to_string_pretty(&manifest).expect("serialize");
    let parsed: yezi_core::self_update::UpdateManifest =
        serde_json::from_str(&json_text).expect("parse by yezi_core");
    assert_eq!(parsed.version, "0.2.4");

    let cn_manifest = build_manifest(
        "YeZi",
        "superMC5657/yezi",
        "gpui-v0.2.4",
        &assets,
        &downloads,
        tmp.path(),
        "https://gh-proxy.com/",
        true,
        "2026-12-06T03:04:12.982Z",
    )
    .expect("build cn manifest");
    assert!(cn_manifest.platforms["darwin-aarch64"].url.starts_with(
        "https://gh-proxy.com/https://github.com/superMC5657/yezi/releases/download/gpui-v0.2.4/"
    ));
}

#[test]
fn bump_updates_workspace_and_tauri_config() {
    let root = repo_root().expect("repo root");
    let args = BumpArgs {
        version: Some("0.0.0-test".to_string()),
        patch: false,
        minor: false,
        major: false,
        dry_run: true,
    };
    let plan = plan_bump(&root, &args).expect("plan bump");
    assert_eq!(plan.next, "0.0.0-test");
    assert!(plan.cargo_toml_changed);
    assert!(plan.cargo_lock_changed);
    assert!(plan.package_json_changed);
    assert!(plan.tauri_conf_changed);
    let tauri = std::fs::read_to_string(root.join("apps/tauri/src-tauri/tauri.conf.json")).unwrap();
    let mut expected: serde_json::Value = serde_json::from_str(&tauri).unwrap();
    expected["version"] = serde_json::json!(plan.next);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&plan.tauri_conf_updated).unwrap(),
        expected
    );
    assert!(plan.cargo_toml_updated.contains("version = \"0.0.0-test\""));
    assert!(plan
        .package_json_updated
        .contains("\"version\": \"0.0.0-test\""));
    assert!(plan
        .tauri_conf_updated
        .contains("\"version\": \"0.0.0-test\""));

    let sample_toml = "[workspace]\nmembers = [\"crates/yezi-core\"]\n\n[workspace.package]\nversion = \"0.2.4\"\n";
    let updated_toml = update_workspace_cargo_toml(sample_toml, "0.3.0").expect("update toml");
    assert!(updated_toml.contains("version = \"0.3.0\""));

    let sample_lock = "[[package]]\nname = \"yezi-core\"\nversion = \"0.2.4\"\n\n[[package]]\nname = \"yezi-gpui\"\nversion = \"0.2.4\"\n\n[[package]]\nname = \"xtask\"\nversion = \"0.2.4\"\n";
    let updated_lock =
        update_cargo_lock(sample_lock, "0.3.0", &["yezi-core", "yezi-gpui", "xtask"])
            .expect("update lock");
    assert_eq!(updated_lock.matches("version = \"0.3.0\"").count(), 3);

    assert_eq!(
        resolve_next_version(
            "0.2.4",
            &BumpArgs {
                version: None,
                patch: true,
                minor: false,
                major: false,
                dry_run: true
            }
        )
        .unwrap(),
        "0.2.5"
    );
    assert_eq!(
        resolve_next_version(
            "0.2.4",
            &BumpArgs {
                version: None,
                patch: false,
                minor: true,
                major: false,
                dry_run: true
            }
        )
        .unwrap(),
        "0.3.0"
    );
    assert_eq!(
        resolve_next_version(
            "0.2.4",
            &BumpArgs {
                version: None,
                patch: false,
                minor: false,
                major: true,
                dry_run: true
            }
        )
        .unwrap(),
        "1.0.0"
    );
}

#[test]
fn parse_github_remote_handles_https_and_ssh() {
    assert_eq!(
        parse_github_repo_from_remote("https://github.com/superMC5657/yezi.git").as_deref(),
        Some("superMC5657/yezi")
    );
    assert_eq!(
        parse_github_repo_from_remote("git@github.com:superMC5657/yezi.git").as_deref(),
        Some("superMC5657/yezi")
    );
}

#[test]
fn gpui_shell_embeds_marker_prefix_verified_by_bundle() {
    let root = repo_root().expect("repo root");
    let main_rs = std::fs::read_to_string(root.join("apps/gpui/src/main.rs"))
        .expect("read yezi-gpui main.rs");
    assert!(
        main_rs.contains(&format!("\"{GPUI_CHANNEL_MARKER_PREFIX}\"")),
        "yezi-gpui main.rs must embed the marker prefix checked by verify_binary_channel"
    );
}

#[test]
fn windows_deeplink_maintenance_runs_before_shell_startup_and_binary_removal() {
    let root = repo_root().unwrap();
    let tauri = root.join("apps/tauri/src-tauri");
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(tauri.join("tauri.conf.json")).unwrap()).unwrap();
    let recovery_script =
        std::fs::read_to_string(root.join("packaging/windows/protocol-recovery.nsh")).unwrap();
    let hooks = config["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .unwrap();
    assert_eq!(
        tauri.join(hooks).canonicalize().unwrap(),
        root.join("packaging/windows/protocol-recovery.nsh")
            .canonicalize()
            .unwrap()
    );
    for (template, shell, startup) in [
        (
            "packaging/windows/installer.nsi",
            "apps/gpui/src/main.rs",
            "single_instance::acquire_or_forward(",
        ),
        (
            "apps/tauri/src-tauri/nsis/installer.nsi",
            "apps/tauri/src-tauri/src/main.rs",
            "yezi_lib::run()",
        ),
    ] {
        let script = std::fs::read_to_string(root.join(template)).unwrap();
        let main = std::fs::read_to_string(root.join(shell)).unwrap();
        assert!(main.find("protocol_maintenance(").unwrap() < main.find(startup).unwrap());
        assert!(!script.contains(r"Software\Classes\yezi"));
        let (install, uninstall) = script.split_once("Section Uninstall").unwrap();
        let recovery = if template.starts_with("packaging/") {
            r#"!include "${PACKAGING_WIN_DIR}\protocol-recovery.nsh""#
        } else {
            r#"!include "{{installer_hooks}}""#
        };
        assert!(install.contains(recovery));
        let hook = |action: &str| {
            format!(r#"ExecWait '"$INSTDIR\${{MAINBINARYNAME}}.exe" --yezi-protocol-{action}'"#)
        };
        let location = install
            .find(r#"WriteRegStr SHCTX "${UNINSTKEY}" "InstallLocation""#)
            .unwrap();
        let published = install
            .find(r#"WriteRegStr SHCTX "${UNINSTKEY}" "MainBinaryName""#)
            .unwrap();
        assert!(location < published && published < install.find(&hook("install")).unwrap());
        let pre_remove = uninstall
            .find("!insertmacro YeZiUninstallProtocol")
            .unwrap();
        let handoff = recovery_script.find(&hook("uninstall")).unwrap();
        let fallback = recovery_script
            .find("!insertmacro YeZiRecoverProtocol")
            .unwrap();
        let failure = &recovery_script[handoff..fallback];
        assert!(failure.contains("${If} ${Errors}"));
        assert!(failure.contains("${OrIf} $R7 != 0"));
        assert!(
            recovery_script
                .find(r#"DeleteRegValue SHCTX "${UNINSTKEY}" "MainBinaryName""#)
                .unwrap()
                < handoff
        );
        let failed_recovery = &recovery_script[fallback..];
        assert!(failed_recovery.contains("SetErrorLevel 1"));
        assert!(failed_recovery.contains("Abort "));
        assert!(
            pre_remove
                < uninstall
                    .find(r#"Delete "$INSTDIR\${MAINBINARYNAME}.exe""#)
                    .unwrap()
        );
    }
}

#[test]
fn installed_binary_names_are_channel_isolated() {
    assert_eq!(ReleaseChannel::Stable.installed_binary_name(), "yezi-gpui");
    assert_eq!(
        ReleaseChannel::Preview.installed_binary_name(),
        "yezi-gpui-preview"
    );
}

#[test]
fn gpui_release_workflow_only_publishes_preview() {
    let root = repo_root().expect("repo root");
    let workflow = std::fs::read_to_string(root.join(".github/workflows/release-gpui.yml"))
        .expect("read release-gpui.yml");
    let preview_prefix = ReleaseChannel::Preview.tag_prefix();
    assert!(workflow.contains(&format!("tags: ['{preview_prefix}*']")));
    assert!(workflow.contains(&format!("^{preview_prefix}${{SEMVER}}$")));
    let (stable_manifest, stable_cn_manifest) = manifest_filenames(ReleaseChannel::Stable);
    assert!(
        workflow.contains(&format!("for f in {stable_manifest} {stable_cn_manifest}")),
        "workflow must refuse to upload the Tauri stable manifests"
    );
    for forbidden in ["TAG_CHANNEL=stable", "--latest", "^v${SEMVER}$"] {
        assert!(
            !workflow.contains(forbidden),
            "release-gpui.yml must not contain stable publishing path `{forbidden}`"
        );
    }
}

/// Entry paths inside the `data.tar.gz` member of an `ar`-format `.deb`.
fn deb_data_paths(deb: &[u8]) -> Vec<String> {
    let mut offset = 8;
    while offset + 60 <= deb.len() {
        let header = &deb[offset..offset + 60];
        let name = String::from_utf8_lossy(&header[..16]).trim().to_string();
        let size: usize = String::from_utf8_lossy(&header[48..58])
            .trim()
            .parse()
            .expect("ar member size");
        let body = &deb[offset + 60..offset + 60 + size];
        if name.trim_end_matches('/') == "data.tar.gz" {
            let mut ar = tar::Archive::new(GzDecoder::new(body));
            return ar
                .entries()
                .expect("data entries")
                .map(|e| {
                    let mut entry = e.expect("entry");
                    if entry.path().unwrap().starts_with("usr/libexec") {
                        assert_eq!(entry.header().mode().unwrap(), 0o755);
                        assert_eq!(entry.header().uid().unwrap(), 0);
                        assert_eq!(entry.header().gid().unwrap(), 0);
                        let mut contents = Vec::new();
                        entry.read_to_end(&mut contents).unwrap();
                        assert_eq!(contents, b"synthetic guard");
                    }
                    entry
                        .path()
                        .expect("path")
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
        }
        offset += 60 + size + (size % 2);
    }
    panic!("data.tar.gz member not found");
}

fn read_png_dimensions(path: &Path) -> (u32, u32) {
    let mut f = std::fs::File::open(path).expect("open png");
    let mut buf = [0u8; 24];
    f.read_exact(&mut buf).expect("read png header");
    assert_eq!(&buf[..8], b"\x89PNG\r\n\x1a\n");
    let w = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]);
    let h = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]);
    (w, h)
}

#[test]
fn installer_lists_only_verified_plugin_resources_and_rejects_tampering() {
    let root = repo_root().unwrap();
    let dir = TempDir::new().unwrap();
    let gen = crate::bundle::nsis_plugin_files(&root, dir.path()).unwrap();
    let include = std::fs::read_to_string(gen).unwrap();
    let files = crate::bundle::plugin_files::read(&root).unwrap();
    assert_eq!(files.len(), 3);
    for (name, expected) in &files {
        assert!(include.contains(&format!("File \"${{PLUGIN_STAGING}}\\{name}\"")));
        assert!(include.contains(&format!("Delete \"$INSTDIR\\plugins\\{name}\"")));
        assert_eq!(
            &std::fs::read(dir.path().join("plugins").join(name)).unwrap(),
            expected
        );
    }
    assert!(!include.contains('*'));
    let alt = dir.path().join("workspace");
    let plugins = alt.join("assets/plugins");
    std::fs::create_dir_all(alt.join("config")).unwrap();
    std::fs::copy(root.join("config/yezi.toml"), alt.join("config/yezi.toml")).unwrap();
    std::fs::create_dir_all(&plugins).unwrap();
    for (name, content) in &files {
        std::fs::write(plugins.join(name), content).unwrap();
    }
    assert!(crate::bundle::plugin_files::read(&alt).is_ok());
    for (name, content) in &files {
        std::fs::remove_file(plugins.join(name)).unwrap();
        assert!(crate::bundle::plugin_files::read(&alt).is_err());
        std::fs::write(plugins.join(name), b"modified").unwrap();
        assert!(crate::bundle::plugin_files::read(&alt).is_err());
        std::fs::write(plugins.join(name), content).unwrap();
    }
    // An internally consistent index must also describe the manifest inside the package.
    use sha2::{Digest, Sha256};
    let mut bad: serde_json::Value = serde_json::from_slice(&files["index.json"]).unwrap();
    bad["packages"][0]["manifest"]["purpose"] = serde_json::json!("different text");
    let bytes = serde_json::to_vec(&bad).unwrap();
    let mut cfg: toml::Value =
        toml::from_str(&std::fs::read_to_string(root.join("config/yezi.toml")).unwrap()).unwrap();
    cfg["plugins"]["bundled_index_sha256"] =
        toml::Value::String(format!("{:x}", Sha256::digest(&bytes)));
    std::fs::write(plugins.join("index.json"), bytes).unwrap();
    std::fs::write(alt.join("config/yezi.toml"), toml::to_string(&cfg).unwrap()).unwrap();
    assert!(crate::bundle::plugin_files::read(&alt).is_err());
}

#[test]
fn repackaging_an_older_binary_with_new_plugins_requires_a_rebuild() {
    use crate::bundle::verify_plugin_pin;
    let dir = TempDir::new().unwrap();
    let root = repo_root().unwrap();
    let binary = dir.path().join("dummy");
    std::fs::write(&binary, b"stale binary").unwrap();
    assert!(verify_plugin_pin(&root, &binary).is_err());
    let cfg: toml::Value =
        toml::from_str(&std::fs::read_to_string(root.join("config/yezi.toml")).unwrap()).unwrap();
    let pin = cfg["plugins"]["bundled_index_sha256"].as_str().unwrap();
    std::fs::write(&binary, format!("binary...{pin}...")).unwrap();
    verify_plugin_pin(&root, &binary).unwrap();
}
