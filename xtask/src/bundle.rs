#[path = "../../packaging/plugin_files.rs"]
pub(crate) mod plugin_files;

use crate::icons::icon_dir;
use crate::latest_json::ChannelArg;
use crate::sign::{decode_secret_key, sign_file_with_key};
use crate::workspace::{
    app_identity, repo_root, run_checked, workspace_version, AppIdentity, ReleaseChannel,
    ReleaseChannelPackagingExt, MAIN_BINARY_NAME,
};
use anyhow::{bail, Context, Result};
use clap::{Args, ValueEnum};
use flate2::write::GzEncoder;
use flate2::Compression;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum BundleTarget {
    Windows,
    Macos,
    Linux,
}

#[derive(Debug, Args)]
pub struct BundleArgs {
    /// Target platform to bundle (defaults to host OS).
    #[arg(long, value_enum)]
    pub target: Option<BundleTarget>,
    /// Target architecture override (e.g., x64, aarch64, all).
    #[arg(long)]
    pub arch: Option<String>,
    /// Comma-separated bundle kinds (e.g., nsis | app,dmg | deb,appimage).
    #[arg(long)]
    pub bundles: Option<String>,
    /// Skip `cargo build --release` and reuse existing binary.
    #[arg(long)]
    pub no_build: bool,
    /// Override path to the built `yezi-gpui` binary (implies --no-build when set).
    #[arg(long)]
    pub binary: Option<PathBuf>,
    /// Release channel for the GPUI bundle (defaults to `preview`, keeping Tauri `stable` isolated).
    #[arg(long, value_enum, default_value_t = ChannelArg::Preview)]
    pub channel: ChannelArg,
    /// Sign produced updater artifacts with `TAURI_SIGNING_PRIVATE_KEY`.
    #[arg(long)]
    pub sign: bool,
}

pub fn run(args: BundleArgs) -> Result<()> {
    let root = repo_root()?;
    let version = workspace_version(&root)?;
    let mut identity = app_identity(&root)?;
    identity.channel = args.channel.into();

    let target = match args.target {
        Some(t) => t,
        None => match std::env::consts::OS {
            "windows" => BundleTarget::Windows,
            "macos" => BundleTarget::Macos,
            "linux" => BundleTarget::Linux,
            other => bail!("unsupported host OS for default bundle target: {other}"),
        },
    };

    let signing_key = if args.sign {
        let raw_key = std::env::var("TAURI_SIGNING_PRIVATE_KEY")
            .context("--sign requires TAURI_SIGNING_PRIVATE_KEY environment variable")?;
        let pw = std::env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").ok();
        Some(decode_secret_key(&raw_key, pw.as_deref())?)
    } else {
        None
    };

    let produced = match target {
        BundleTarget::Windows => bundle_windows(&root, &version, &identity, &args)?,
        BundleTarget::Macos => bundle_macos(&root, &version, &identity, &args)?,
        BundleTarget::Linux => bundle_linux(&root, &version, &identity, &args)?,
    };

    if let Some(sk) = signing_key.as_ref() {
        for artifact in &produced {
            if artifact.signable {
                let sig_b64 = sign_file_with_key(&artifact.path, sk)?;
                let mut sig_os = artifact.path.as_os_str().to_os_string();
                sig_os.push(".sig");
                let sig_path = PathBuf::from(sig_os);
                std::fs::write(&sig_path, sig_b64)
                    .with_context(|| format!("write signature {}", sig_path.display()))?;
                println!("Signed -> {}", sig_path.display());
            }
        }
    }

    Ok(())
}

#[derive(Debug, Clone)]
pub struct BundleArtifact {
    pub path: PathBuf,
    pub signable: bool,
}

fn bundle_windows(
    root: &Path,
    version: &str,
    identity: &AppIdentity,
    args: &BundleArgs,
) -> Result<Vec<BundleArtifact>> {
    let binary_path = match &args.binary {
        Some(p) => p.clone(),
        None => {
            if !args.no_build {
                let mut cmd = Command::new("cargo");
                cmd.current_dir(root)
                    .env("YEZI_GPUI_CHANNEL", identity.channel.as_str())
                    .args(["build", "--release", "-p", "yezi-gpui"]);
                run_checked(&mut cmd, "cargo build --release -p yezi-gpui")?;
            }
            root.join("target")
                .join("release")
                .join(format!("{MAIN_BINARY_NAME}.exe"))
        }
    };
    if !binary_path.is_file() {
        bail!(
            "Windows release binary not found: {}",
            binary_path.display()
        );
    }
    verify_binary_channel(&binary_path, identity.channel)?;
    verify_plugin_pin(root, &binary_path)?;

    let makensis = find_makensis()?;
    let nsis_dir = root
        .join("target")
        .join("release")
        .join("bundle-gpui")
        .join(identity.channel.as_str())
        .join("nsis");
    std::fs::create_dir_all(&nsis_dir)?;

    let out_file = nsis_dir.join(format!(
        "{}_{version}_x64-setup.exe",
        identity.artifact_prefix()
    ));
    let win_pkg_dir = root.join("packaging").join("windows");
    let nsi_script = win_pkg_dir.join("installer.nsi");
    let icon_ico = icon_dir(root, identity.channel).join("icon.ico");
    let license_path = root.join("LICENSE");
    let plugin_include = nsis_plugin_files(root, &nsis_dir)?;

    let binary_size_kb = std::fs::metadata(&binary_path)?.len().div_ceil(1024).max(1);
    let version_with_build = numeric_version_with_build(version);

    let mut cmd = Command::new(&makensis);
    cmd.current_dir(&win_pkg_dir);
    cmd.arg("/V3");
    cmd.arg(format!("-DPACKAGING_WIN_DIR={}", win_pkg_dir.display()));
    cmd.arg(format!("-DMANUFACTURER={}", identity.manufacturer()));
    cmd.arg(format!("-DPRODUCTNAME={}", identity.product_name()));
    cmd.arg(format!("-DVERSION={version}"));
    cmd.arg(format!("-DVERSIONWITHBUILD={version_with_build}"));
    cmd.arg(format!("-DHOMEPAGE={}", identity.homepage));
    cmd.arg("-DINSTALLMODE=currentUser");
    cmd.arg(format!("-DLICENSE={}", license_path.display()));
    cmd.arg(format!("-DPLUGIN_INCLUDE={}", plugin_include.display()));
    cmd.arg(format!(
        "-DPLUGIN_STAGING={}",
        nsis_dir.join("plugins").display()
    ));
    cmd.arg(format!("-DINSTALLERICON={}", icon_ico.display()));
    cmd.arg(format!("-DUNINSTALLERICON={}", icon_ico.display()));
    cmd.arg(format!(
        "-DMAINBINARYNAME={}",
        identity.channel.installed_binary_name()
    ));
    cmd.arg(format!("-DMAINBINARYSRCPATH={}", binary_path.display()));
    cmd.arg(format!("-DBUNDLEID={}", identity.effective_identifier()));
    cmd.arg(format!("-DCOPYRIGHT={}", crate::workspace::COPYRIGHT));
    cmd.arg(format!("-DOUTFILE={}", out_file.display()));
    cmd.arg("-DARCH=x64");
    cmd.arg("-DALLOWDOWNGRADES=true");
    cmd.arg("-DDISPLAYLANGUAGESELECTOR=false");
    cmd.arg(format!("-DESTIMATEDSIZE={binary_size_kb}"));
    cmd.arg("-DSTARTMENUFOLDER=");
    cmd.arg(&nsi_script);

    run_checked(&mut cmd, "makensis")?;
    if !out_file.is_file() {
        bail!("makensis did not produce {}", out_file.display());
    }
    println!("Built Windows NSIS installer -> {}", out_file.display());

    Ok(vec![BundleArtifact {
        path: out_file,
        signable: true,
    }])
}

fn bundle_macos(
    root: &Path,
    version: &str,
    identity: &AppIdentity,
    args: &BundleArgs,
) -> Result<Vec<BundleArtifact>> {
    let channel = identity.channel;
    let arches: Vec<(&str, &str)> = match args.arch.as_deref().unwrap_or("all") {
        "aarch64" | "arm64" => vec![("aarch64-apple-darwin", "aarch64")],
        "x64" | "x86_64" => vec![("x86_64-apple-darwin", "x64")],
        "all" => vec![
            ("aarch64-apple-darwin", "aarch64"),
            ("x86_64-apple-darwin", "x64"),
        ],
        other => bail!("unsupported macOS arch '{other}' (expected aarch64, x64, or all)"),
    };

    let want_kinds = parse_bundle_kinds(args.bundles.as_deref(), &["app", "dmg"]);
    let want_app = want_kinds.iter().any(|k| k == "app");
    let want_dmg = want_kinds.iter().any(|k| k == "dmg");

    let mut artifacts = Vec::new();
    let plist_template = std::fs::read_to_string(root.join("packaging/macos/Info.plist"))
        .context("read packaging/macos/Info.plist")?;
    let icns_path = icon_dir(root, channel).join("icon.icns");

    for (rust_target, arch_tag) in arches {
        let binary_path = match &args.binary {
            Some(p) => p.clone(),
            None => {
                if !args.no_build {
                    let mut cmd = Command::new("cargo");
                    cmd.current_dir(root)
                        .env("YEZI_GPUI_CHANNEL", identity.channel.as_str())
                        .args([
                            "build",
                            "--release",
                            "--target",
                            rust_target,
                            "-p",
                            "yezi-gpui",
                        ]);
                    run_checked(&mut cmd, &format!("cargo build --target {rust_target}"))?;
                }
                root.join("target")
                    .join(rust_target)
                    .join("release")
                    .join(MAIN_BINARY_NAME)
            }
        };
        if !binary_path.is_file() {
            bail!("macOS release binary not found: {}", binary_path.display());
        }
        verify_binary_channel(&binary_path, channel)?;
        verify_plugin_pin(root, &binary_path)?;

        let bundle_base = root
            .join("target")
            .join(rust_target)
            .join("release")
            .join("bundle-gpui")
            .join(channel.as_str());
        let macos_dir = bundle_base.join("macos");
        let app_dir = macos_dir.join(format!("{}.app", identity.product_name()));
        let plist = render_macos_info_plist_for(
            &plist_template,
            version,
            identity.product_name(),
            &identity.effective_identifier(),
        );
        write_macos_app_bundle(&app_dir, &binary_path, &icns_path, &plist)?;

        if want_app {
            let tar_gz_path = macos_dir.join(format!(
                "{}_{version}_{arch_tag}.app.tar.gz",
                identity.artifact_prefix()
            ));
            write_app_tar_gz(&app_dir, &tar_gz_path)?;
            println!("Built macOS updater tarball -> {}", tar_gz_path.display());
            artifacts.push(BundleArtifact {
                path: tar_gz_path,
                signable: true,
            });
        }

        if want_dmg {
            if std::env::consts::OS != "macos" {
                bail!("building .dmg requires macOS `hdiutil`");
            }
            let dmg_dir = bundle_base.join("dmg");
            std::fs::create_dir_all(&dmg_dir)?;
            let dmg_path = dmg_dir.join(format!(
                "{}_{version}_{arch_tag}.dmg",
                identity.artifact_prefix()
            ));
            create_macos_dmg(&app_dir, &dmg_path, identity.product_name())?;
            println!("Built macOS DMG -> {}", dmg_path.display());
            artifacts.push(BundleArtifact {
                path: dmg_path,
                signable: false,
            });
        }
    }

    Ok(artifacts)
}

/// Render `Info.plist` with channel-isolated product name and bundle identifier.
#[cfg(test)]
pub fn render_macos_info_plist(template: &str, version: &str, channel: ReleaseChannel) -> String {
    let product_name = channel.product_name();
    let bundle_id = match channel {
        ReleaseChannel::Preview => format!("{}.preview", crate::workspace::DEFAULT_IDENTIFIER),
        ReleaseChannel::Stable => crate::workspace::DEFAULT_IDENTIFIER.to_string(),
    };
    render_macos_info_plist_for(template, version, product_name, &bundle_id)
}

/// Render `Info.plist` with explicit channel product name and effective bundle identifier.
pub fn render_macos_info_plist_for(
    template: &str,
    version: &str,
    product_name: &str,
    bundle_id: &str,
) -> String {
    let short_version = numeric_version(version);

    template
        .replace("@PRODUCT_NAME@", product_name)
        .replace("@EXECUTABLE@", MAIN_BINARY_NAME)
        .replace("@BUNDLE_ID@", bundle_id)
        .replace("@SHORT_VERSION@", short_version)
        .replace("@VERSION@", version)
}

/// Assemble a `.app` bundle whose `Info.plist` uses the default bundle identifier.
#[cfg(test)]
pub fn assemble_macos_app_bundle(
    app_dir: &Path,
    binary_path: &Path,
    icns_path: &Path,
    plist_template: &str,
    version: &str,
    channel: ReleaseChannel,
) -> Result<()> {
    let plist = render_macos_info_plist(plist_template, version, channel);
    write_macos_app_bundle(app_dir, binary_path, icns_path, &plist)
}

const LICENSE_FILES: [(&str, &[u8]); 3] = [
    ("LICENSE", include_bytes!("../../LICENSE")),
    ("NOTICE", include_bytes!("../../NOTICE")),
    (
        "LICENSE-APACHE",
        include_bytes!("../../apps/gpui/vendor/gpui_platform_windows/LICENSE-APACHE"),
    ),
];

fn write_plugins(root: &Path, dir: &Path) -> Result<()> {
    let files = plugin_files::read(root)?;
    std::fs::create_dir_all(dir)?;
    for (name, data) in files {
        std::fs::write(dir.join(name), data)?;
    }
    Ok(())
}

pub(crate) fn nsis_plugin_files(root: &Path, out: &Path) -> Result<PathBuf> {
    let files = plugin_files::read(root)?;
    let mut include = String::from("!macro InstallPlugins\n  SetOutPath \"$INSTDIR\\plugins\"\n");
    let staging = out.join("plugins");
    std::fs::create_dir_all(&staging)?;
    for (file, bytes) in &files {
        std::fs::write(staging.join(file), bytes)?;
        include.push_str(&format!("  File \"${{PLUGIN_STAGING}}\\{file}\"\n"));
    }
    include.push_str("  SetOutPath \"$INSTDIR\"\n!macroend\n!macro RemovePlugins\n");
    for file in files.keys() {
        include.push_str(&format!("  Delete \"$INSTDIR\\plugins\\{file}\"\n"));
    }
    include.push_str("  RMDir \"$INSTDIR\\plugins\"\n!macroend\n");
    let path = out.join("plugins.nsh");
    std::fs::write(&path, include)?;
    Ok(path)
}

fn write_licenses(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for (name, data) in LICENSE_FILES {
        std::fs::write(dir.join(name), data)?;
    }
    Ok(())
}

/// Assemble a `.app` bundle from an already rendered `Info.plist`.
pub fn write_macos_app_bundle(
    app_dir: &Path,
    binary_path: &Path,
    icns_path: &Path,
    plist_rendered: &str,
) -> Result<()> {
    if app_dir.exists() {
        std::fs::remove_dir_all(app_dir)?;
    }
    let contents = app_dir.join("Contents");
    let macos_bin_dir = contents.join("MacOS");
    let resources_dir = contents.join("Resources");
    std::fs::create_dir_all(&macos_bin_dir)?;
    write_licenses(&resources_dir)?;
    write_plugins(&repo_root()?, &resources_dir.join("plugins"))?;

    let dst_bin = macos_bin_dir.join(MAIN_BINARY_NAME);
    std::fs::copy(binary_path, &dst_bin)
        .with_context(|| format!("copy binary to {}", dst_bin.display()))?;
    set_executable(&dst_bin)?;

    std::fs::copy(icns_path, resources_dir.join("icon.icns"))
        .with_context(|| format!("copy icon.icns from {}", icns_path.display()))?;

    std::fs::write(contents.join("Info.plist"), plist_rendered)?;
    Ok(())
}

pub fn write_app_tar_gz(app_dir: &Path, tar_gz_path: &Path) -> Result<()> {
    if let Some(parent) = tar_gz_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(tar_gz_path)?;
    let enc = GzEncoder::new(file, Compression::default());
    let mut tar_builder = tar::Builder::new(enc);

    let app_name = app_dir.file_name().context("missing .app directory name")?;
    append_dir_recursive(
        &mut tar_builder,
        app_dir,
        Path::new(app_name),
        MAIN_BINARY_NAME,
    )?;
    let enc = tar_builder.into_inner()?;
    enc.finish()?;
    Ok(())
}

fn append_dir_recursive<W: Write>(
    builder: &mut tar::Builder<W>,
    src_dir: &Path,
    tar_prefix: &Path,
    exec_name: &str,
) -> Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(src_dir)?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        let rel = tar_prefix.join(&name);
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            builder.append_data(&mut header, &rel, std::io::empty())?;
            append_dir_recursive(builder, &path, &rel, exec_name)?;
        } else if meta.is_file() {
            let mut f = std::fs::File::open(&path)?;
            let mut header = tar::Header::new_gnu();
            header.set_size(meta.len());
            let is_exec = name == exec_name || path.parent().is_some_and(|p| p.ends_with("MacOS"));
            header.set_mode(if is_exec { 0o755 } else { 0o644 });
            header.set_cksum();
            builder.append_data(&mut header, &rel, &mut f)?;
        }
    }
    Ok(())
}

fn create_macos_dmg(app_dir: &Path, dmg_path: &Path, product_name: &str) -> Result<()> {
    let staging = dmg_path
        .parent()
        .context("dmg parent")?
        .join("_dmg_staging");
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    std::fs::create_dir_all(&staging)?;

    let staged_app = staging.join(format!("{product_name}.app"));
    let mut ditto_cmd = Command::new("ditto");
    ditto_cmd.arg(app_dir).arg(&staged_app);
    run_checked(&mut ditto_cmd, "ditto .app into dmg staging")?;

    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", staging.join("Applications"))?;

    if dmg_path.exists() {
        std::fs::remove_file(dmg_path)?;
    }
    let mut hdiutil = Command::new("hdiutil");
    hdiutil
        .args(["create", "-volname", product_name, "-srcfolder"])
        .arg(&staging)
        .args(["-ov", "-format", "UDZO"])
        .arg(dmg_path);
    run_checked(&mut hdiutil, "hdiutil create")?;

    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

fn bundle_linux(
    root: &Path,
    version: &str,
    identity: &AppIdentity,
    args: &BundleArgs,
) -> Result<Vec<BundleArtifact>> {
    let channel = identity.channel;
    let binary_path = match &args.binary {
        Some(p) => p.clone(),
        None => {
            if !args.no_build {
                let mut cmd = Command::new("cargo");
                cmd.current_dir(root)
                    .env("YEZI_GPUI_CHANNEL", channel.as_str())
                    .args(["build", "--release", "-p", "yezi-gpui"]);
                run_checked(&mut cmd, "cargo build --release -p yezi-gpui")?;
            }
            root.join("target").join("release").join(MAIN_BINARY_NAME)
        }
    };
    if !binary_path.is_file() {
        bail!("Linux release binary not found: {}", binary_path.display());
    }
    verify_binary_channel(&binary_path, channel)?;
    verify_plugin_pin(root, &binary_path)?;

    let want_kinds = parse_bundle_kinds(args.bundles.as_deref(), &["deb", "appimage"]);
    let want_deb = want_kinds.iter().any(|k| k == "deb");
    let want_appimage = want_kinds.iter().any(|k| k == "appimage");

    let bundle_base = root
        .join("target")
        .join("release")
        .join("bundle-gpui")
        .join(channel.as_str());
    let desktop_template = std::fs::read_to_string(root.join("packaging/linux/yezi.desktop"))
        .context("read packaging/linux/yezi.desktop")?;
    let desktop_content = render_linux_desktop(&desktop_template, channel);

    let mut artifacts = Vec::new();

    if want_deb {
        if !args.no_build && args.binary.is_none() {
            let mut cmd = Command::new("cargo");
            cmd.current_dir(root).args([
                "build",
                "--locked",
                "--release",
                "-p",
                "yezi-desktop",
                "--bin",
                "yezi-deb-guard",
            ]);
            run_checked(&mut cmd, "build the Linux package guard")?;
        }
        let guard = binary_path.with_file_name("yezi-deb-guard");
        let deb_dir = bundle_base.join("deb");
        std::fs::create_dir_all(&deb_dir)?;
        let deb_path = deb_dir.join(format!(
            "{}_{version}_amd64.deb",
            identity.artifact_prefix()
        ));
        build_linux_deb(
            root,
            &binary_path,
            &guard,
            &desktop_content,
            version,
            channel,
            &deb_path,
        )?;
        println!("Built Linux .deb -> {}", deb_path.display());
        artifacts.push(BundleArtifact {
            path: deb_path,
            signable: true,
        });
    }

    if want_appimage {
        let appimage_dir = bundle_base.join("appimage");
        std::fs::create_dir_all(&appimage_dir)?;
        let appdir = appimage_dir.join(format!("{}.AppDir", identity.artifact_prefix()));
        assemble_linux_appdir(root, &binary_path, &desktop_content, channel, &appdir)?;

        let appimage_path = appimage_dir.join(format!(
            "{}_{version}_amd64.AppImage",
            identity.artifact_prefix()
        ));
        let tool = find_appimagetool()?;
        let mut cmd = Command::new(tool);
        cmd.env("ARCH", "x86_64")
            .env("APPIMAGE_EXTRACT_AND_RUN", "1")
            .arg(&appdir)
            .arg(&appimage_path);
        run_checked(&mut cmd, "appimagetool")?;
        if !appimage_path.is_file() {
            bail!("appimagetool did not produce {}", appimage_path.display());
        }
        println!("Built Linux AppImage -> {}", appimage_path.display());
        artifacts.push(BundleArtifact {
            path: appimage_path,
            signable: true,
        });
    }

    Ok(artifacts)
}

pub fn render_linux_desktop(template: &str, channel: ReleaseChannel) -> String {
    template
        .replace("@PRODUCT_NAME@", channel.product_name())
        .replace("@EXECUTABLE@", channel.installed_binary_name())
        .replace("@ICON_NAME@", channel.linux_icon_name())
        .replace("@WM_CLASS@", MAIN_BINARY_NAME)
}

pub fn assemble_linux_appdir(
    root: &Path,
    binary_path: &Path,
    desktop_content: &str,
    channel: ReleaseChannel,
    appdir: &Path,
) -> Result<()> {
    let desktop_stem = channel.linux_desktop_stem();
    let icon_name = channel.linux_icon_name();
    if appdir.exists() {
        std::fs::remove_dir_all(appdir)?;
    }
    let usr_bin = appdir.join("usr/bin");
    let usr_apps = appdir.join("usr/share/applications");
    std::fs::create_dir_all(&usr_bin)?;
    std::fs::create_dir_all(&usr_apps)?;

    let bin_name = channel.installed_binary_name();
    write_licenses(
        &appdir
            .join("usr/share/doc")
            .join(channel.deb_package_name()),
    )?;
    write_plugins(root, &appdir.join("usr/lib").join(bin_name).join("plugins"))?;
    let bin_dest = usr_bin.join(bin_name);
    std::fs::copy(binary_path, &bin_dest)?;
    set_executable(&bin_dest)?;

    let desktop_filename = format!("{desktop_stem}.desktop");
    std::fs::write(usr_apps.join(&desktop_filename), desktop_content)?;
    std::fs::write(appdir.join(&desktop_filename), desktop_content)?;

    copy_linux_hicolor_icons(
        &icon_dir(root, channel),
        &appdir.join("usr/share/icons/hicolor"),
        icon_name,
    )?;
    let icon_src = icon_dir(root, channel).join("128x128@2x.png");
    std::fs::copy(&icon_src, appdir.join(format!("{icon_name}.png")))?;
    std::fs::copy(&icon_src, appdir.join(".DirIcon"))?;

    let apprun = appdir.join("AppRun");
    std::fs::write(
        &apprun,
        format!("#!/bin/sh\nHERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\nexec \"$HERE/usr/bin/{bin_name}\" \"$@\"\n"),
    )?;
    set_executable(&apprun)?;
    Ok(())
}

/// Assemble a Debian `.deb` archive purely in Rust (`!<arch>\n` + `debian-binary` + `control.tar.gz` + `data.tar.gz`).
pub fn build_linux_deb(
    root: &Path,
    binary_path: &Path,
    guard_path: &Path,
    desktop_content: &str,
    version: &str,
    channel: ReleaseChannel,
    deb_path: &Path,
) -> Result<()> {
    let guard = std::fs::read(guard_path)
        .with_context(|| format!("read package guard {}", guard_path.display()))?;
    let guard_name = match channel {
        ReleaseChannel::Stable => "usr/libexec/yezi-deb-guard",
        ReleaseChannel::Preview => "usr/libexec/yezi-deb-guard-preview",
    };
    let deb_pkg_name = channel.deb_package_name();
    let desktop_stem = channel.linux_desktop_stem();
    let icon_name = channel.linux_icon_name();
    let bin_bytes = std::fs::read(binary_path)
        .with_context(|| format!("read binary {}", binary_path.display()))?;
    let control_tpl = std::fs::read_to_string(root.join("packaging/linux/deb/control"))
        .context("read packaging/linux/deb/control")?;
    let postinst = std::fs::read_to_string(root.join("packaging/linux/deb/postinst"))
        .context("read packaging/linux/deb/postinst")?;
    let prerm = std::fs::read_to_string(root.join("packaging/linux/deb/prerm"))
        .context("read packaging/linux/deb/prerm")?;
    let postrm = std::fs::read_to_string(root.join("packaging/linux/deb/postrm"))
        .context("read packaging/linux/deb/postrm")?;

    let mut total_bytes =
        bin_bytes.len() as u64 + desktop_content.len() as u64 + guard.len() as u64;
    let mut loaded_icons = Vec::with_capacity(LINUX_HICOLOR_ICONS.len());
    for &(size_dir, src_name) in LINUX_HICOLOR_ICONS {
        let data = std::fs::read(icon_dir(root, channel).join(src_name))
            .with_context(|| format!("read icon {src_name}"))?;
        total_bytes += data.len() as u64;
        loaded_icons.push((format!("{size_dir}/apps/{icon_name}.png"), data));
    }
    total_bytes += LICENSE_FILES
        .iter()
        .map(|(_, bytes)| bytes.len() as u64)
        .sum::<u64>();
    let plugins = plugin_files::read(root)?;
    total_bytes += plugins
        .values()
        .map(|bytes| bytes.len() as u64)
        .sum::<u64>();
    let installed_kb = total_bytes.div_ceil(1024).max(1);

    let deb_version = version.replace('-', "~");
    let control = control_tpl
        .replace("@PACKAGE_NAME@", deb_pkg_name)
        .replace("@VERSION@", &deb_version)
        .replace("@INSTALLED_SIZE@", &installed_kb.to_string());
    if !control.contains(&format!("Package: {deb_pkg_name}")) {
        bail!("control template must define Package: {deb_pkg_name}");
    }

    // Build data.tar.gz
    let mut data_tar_gz = Vec::new();
    {
        let enc = GzEncoder::new(&mut data_tar_gz, Compression::default());
        let mut tar = tar::Builder::new(enc);
        append_tar_bytes(&mut tar, guard_name, &guard, 0o755)?;
        append_tar_bytes(
            &mut tar,
            &format!("usr/bin/{}", channel.installed_binary_name()),
            &bin_bytes,
            0o755,
        )?;
        append_tar_bytes(
            &mut tar,
            &format!("usr/share/applications/{desktop_stem}.desktop"),
            desktop_content.as_bytes(),
            0o644,
        )?;
        for (name, data) in LICENSE_FILES {
            append_tar_bytes(
                &mut tar,
                &format!("usr/share/doc/{deb_pkg_name}/{name}"),
                data,
                0o644,
            )?;
        }
        for (name, bytes) in plugins {
            append_tar_bytes(
                &mut tar,
                &format!("usr/lib/{}/plugins/{name}", channel.installed_binary_name()),
                &bytes,
                0o644,
            )?;
        }
        for (rel_hicolor, bytes) in &loaded_icons {
            append_tar_bytes(
                &mut tar,
                &format!("usr/share/icons/hicolor/{rel_hicolor}"),
                bytes,
                0o644,
            )?;
        }
        let enc = tar.into_inner()?;
        enc.finish()?;
    }

    // Build control.tar.gz
    let mut control_tar_gz = Vec::new();
    {
        let enc = GzEncoder::new(&mut control_tar_gz, Compression::default());
        let mut tar = tar::Builder::new(enc);
        append_tar_bytes(&mut tar, "./control", control.as_bytes(), 0o644)?;
        append_tar_bytes(&mut tar, "./postinst", postinst.as_bytes(), 0o755)?;
        append_tar_bytes(&mut tar, "./prerm", prerm.as_bytes(), 0o755)?;
        append_tar_bytes(&mut tar, "./postrm", postrm.as_bytes(), 0o755)?;
        let enc = tar.into_inner()?;
        enc.finish()?;
    }

    // Write Unix `ar` archive
    if let Some(parent) = deb_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::fs::File::create(deb_path)?;
    out.write_all(b"!<arch>\n")?;
    write_ar_member(&mut out, "debian-binary", b"2.0\n")?;
    write_ar_member(&mut out, "control.tar.gz", &control_tar_gz)?;
    write_ar_member(&mut out, "data.tar.gz", &data_tar_gz)?;
    out.flush()?;
    Ok(())
}

fn append_tar_bytes<W: Write>(
    tar: &mut tar::Builder<W>,
    path: &str,
    data: &[u8],
    mode: u32,
) -> Result<()> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(mode);
    header.set_uid(0);
    header.set_gid(0);
    header.set_cksum();
    tar.append_data(&mut header, path, data)?;
    Ok(())
}

fn write_ar_member<W: Write>(out: &mut W, name: &str, data: &[u8]) -> Result<()> {
    let header = format!(
        "{:<16}{:<12}{:<6}{:<6}{:<8}{:<10}`\n",
        name,
        0,
        0,
        0,
        "100644",
        data.len()
    );
    assert_eq!(header.len(), 60);
    out.write_all(header.as_bytes())?;
    out.write_all(data)?;
    if data.len() % 2 == 1 {
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// `hicolor` theme size directories and their `assets/brand/icons` sources;
/// `128x128@2x.png` is a 256 px raster, so it belongs in the plain `256x256` bucket.
const LINUX_HICOLOR_ICONS: &[(&str, &str)] = &[
    ("32x32", "32x32.png"),
    ("128x128", "128x128.png"),
    ("256x256", "128x128@2x.png"),
    ("512x512", "icon.png"),
];

fn copy_linux_hicolor_icons(icons: &Path, hicolor_dir: &Path, icon_name: &str) -> Result<()> {
    for &(size_dir, src) in LINUX_HICOLOR_ICONS {
        let dest = hicolor_dir
            .join(size_dir)
            .join("apps")
            .join(format!("{icon_name}.png"));
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(icons.join(src), dest)?;
    }
    Ok(())
}

fn set_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn parse_bundle_kinds(raw: Option<&str>, defaults: &[&str]) -> Vec<String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s
            .split(',')
            .map(|k| k.trim().to_ascii_lowercase())
            .filter(|k| !k.is_empty())
            .collect(),
        None => defaults.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// A prebuilt client can be from the right channel but pinned to a different distribution.
pub(crate) fn verify_plugin_pin(root: &Path, binary: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    let files = plugin_files::read(root)?;
    let pin = format!("{:x}", Sha256::digest(&files["index.json"]));
    let bytes = std::fs::read(binary)?;
    if !bytes.windows(pin.len()).any(|part| part == pin.as_bytes()) {
        bail!(
            "rebuild {} with the current bundled plugin index",
            binary.display()
        );
    }
    Ok(())
}

/// Prefix of the compile-time channel marker that `apps/gpui/src/main.rs` embeds via
/// `concat!` (which only accepts literals, so the shell repeats it; `tests.rs` guards the parity).
pub const GPUI_CHANNEL_MARKER_PREFIX: &str = "YEZI_GPUI_BUILD_CHANNEL=";

/// Full marker bytes embedded by a `yezi-gpui` binary built for `channel`.
pub fn gpui_channel_marker(channel: ReleaseChannel) -> String {
    format!("{GPUI_CHANNEL_MARKER_PREFIX}{}", channel.as_str())
}

/// Verify that a built `yezi-gpui` binary carries the embedded compile-time channel marker
/// matching the requested bundle channel, preventing cross-channel packaging mismatches.
pub fn verify_binary_channel(binary_path: &Path, expected: ReleaseChannel) -> Result<()> {
    let bytes = std::fs::read(binary_path)
        .with_context(|| format!("read binary for channel check {}", binary_path.display()))?;
    let contains = |channel: ReleaseChannel| {
        let marker = gpui_channel_marker(channel);
        bytes.windows(marker.len()).any(|w| w == marker.as_bytes())
    };
    let has_preview = contains(ReleaseChannel::Preview);
    let has_stable = contains(ReleaseChannel::Stable);

    match (has_preview, has_stable, expected) {
        (true, false, ReleaseChannel::Preview) | (false, true, ReleaseChannel::Stable) => Ok(()),
        (true, false, ReleaseChannel::Stable) => bail!(
            "binary {} was compiled for channel 'preview', but --channel 'stable' was requested; rebuild with YEZI_GPUI_CHANNEL=stable",
            binary_path.display()
        ),
        (false, true, ReleaseChannel::Preview) => bail!(
            "binary {} was compiled for channel 'stable', but --channel 'preview' was requested; rebuild with YEZI_GPUI_CHANNEL=preview",
            binary_path.display()
        ),
        (true, true, _) => bail!(
            "binary {} contains ambiguous channel markers (both preview and stable)",
            binary_path.display()
        ),
        (false, false, _) => bail!(
            "binary {} is missing YEZI_GPUI_BUILD_CHANNEL marker; rebuild yezi-gpui with YEZI_GPUI_CHANNEL={}",
            binary_path.display(),
            expected.as_str()
        ),
    }
}

fn numeric_version(version: &str) -> &str {
    version.split(['-', '+']).next().unwrap_or(version)
}

pub fn numeric_version_with_build(version: &str) -> String {
    let core = numeric_version(version);
    let mut parts: Vec<&str> = core.split('.').collect();
    while parts.len() < 3 {
        parts.push("0");
    }
    format!("{}.{}.{}.0", parts[0], parts[1], parts[2])
}

fn find_makensis() -> Result<PathBuf> {
    if let Ok(explicit) = std::env::var("MAKENSIS_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Ok(p);
        }
    }
    if Command::new("makensis").arg("-VERSION").output().is_ok() {
        return Ok(PathBuf::from("makensis"));
    }
    let mut candidates = vec![
        PathBuf::from(r"C:\Program Files (x86)\NSIS\makensis.exe"),
        PathBuf::from(r"C:\Program Files\NSIS\makensis.exe"),
    ];
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local_app_data)
                .join("tauri")
                .join("NSIS")
                .join("Bin")
                .join("makensis.exe"),
        );
    }
    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    bail!("makensis not found in PATH, Program Files, or %LOCALAPPDATA%\\tauri\\NSIS\\Bin");
}

fn find_appimagetool() -> Result<PathBuf> {
    if let Ok(explicit) = std::env::var("APPIMAGETOOL") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Ok(p);
        }
    }
    if Command::new("appimagetool")
        .arg("--version")
        .output()
        .is_ok()
    {
        return Ok(PathBuf::from("appimagetool"));
    }
    let cache = PathBuf::from("/tmp/appimagetool");
    if cache.is_file() {
        return Ok(cache);
    }
    bail!("appimagetool not found in PATH or APPIMAGETOOL");
}
