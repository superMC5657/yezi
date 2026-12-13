use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DESKTOP_ICONS_DIR: &str = "assets/brand/icons";
pub const PRODUCT_NAME: &str = "YeZi";
/// Fallback identifier when `[app].identifier` is absent; mirrors `yezi-core` schema default.
pub const DEFAULT_IDENTIFIER: &str = "com.yezi.app";
/// Cargo bin target name of the GPUI shell (`target/<profile>/yezi-gpui[.exe]`).
pub const MAIN_BINARY_NAME: &str = "yezi-gpui";
/// Installed executable name of the preview channel, so preview and stable never share
/// `/usr/bin/<name>` on Linux or a Windows image name targeted by installer `taskkill`.
pub const PREVIEW_INSTALLED_BINARY_NAME: &str = "yezi-gpui-preview";
pub const DEB_PACKAGE_NAME: &str = "ye-zi";
pub const PREVIEW_DEB_PACKAGE_NAME: &str = "ye-zi-preview";
pub const COPYRIGHT: &str = "Copyright (c) superMC. Licensed under GPL-3.0-only.";

/// Resolve the repository root from `CARGO_MANIFEST_DIR` (preferred) or cwd.
pub fn repo_root() -> Result<PathBuf> {
    if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
        let p = PathBuf::from(manifest_dir);
        if p.file_name().is_some_and(|n| n == "xtask") {
            if let Some(root) = p.parent() {
                if root.join("Cargo.toml").is_file() {
                    return Ok(root.to_path_buf());
                }
            }
        }
    }
    let mut cur = std::env::current_dir().context("read current working directory")?;
    loop {
        if cur.join("Cargo.toml").is_file() && cur.join("xtask/Cargo.toml").is_file() {
            return Ok(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    bail!("could not locate repository root containing Cargo.toml and xtask/Cargo.toml");
}

pub use yezi_model::ReleaseChannel;

/// Packaging-specific naming helpers layered on top of shared [`ReleaseChannel`].
pub trait ReleaseChannelPackagingExt {
    fn tag_prefix(self) -> &'static str;
    fn artifact_prefix(self) -> &'static str;
    fn deb_package_name(self) -> &'static str;
    fn linux_desktop_stem(self) -> &'static str;
    fn linux_icon_name(self) -> &'static str;
    fn installed_binary_name(self) -> &'static str;
}

impl ReleaseChannelPackagingExt for ReleaseChannel {
    fn tag_prefix(self) -> &'static str {
        match self {
            Self::Preview => "gpui-v",
            Self::Stable => "v",
        }
    }

    fn artifact_prefix(self) -> &'static str {
        match self {
            Self::Preview => "YeZi-Preview",
            Self::Stable => PRODUCT_NAME,
        }
    }

    fn deb_package_name(self) -> &'static str {
        match self {
            Self::Preview => PREVIEW_DEB_PACKAGE_NAME,
            Self::Stable => DEB_PACKAGE_NAME,
        }
    }

    fn linux_desktop_stem(self) -> &'static str {
        match self {
            Self::Preview => "YeZi-Preview",
            Self::Stable => "YeZi",
        }
    }

    fn linux_icon_name(self) -> &'static str {
        match self {
            Self::Preview => "yezi-preview",
            Self::Stable => "yezi",
        }
    }

    fn installed_binary_name(self) -> &'static str {
        match self {
            Self::Preview => PREVIEW_INSTALLED_BINARY_NAME,
            Self::Stable => MAIN_BINARY_NAME,
        }
    }
}

/// Read `[workspace.package].version` from root `Cargo.toml`.
pub fn workspace_version(root: &Path) -> Result<String> {
    let raw = std::fs::read_to_string(root.join("Cargo.toml")).context("read root Cargo.toml")?;
    let doc: toml::Value = toml::from_str(&raw).context("parse root Cargo.toml")?;
    doc.get("workspace")
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .context("missing [workspace.package].version in root Cargo.toml")
}

/// Discover all workspace member crate names from root `Cargo.toml` (`[workspace].members`).
pub fn discover_workspace_packages(root: &Path) -> Result<Vec<String>> {
    let raw = std::fs::read_to_string(root.join("Cargo.toml")).context("read root Cargo.toml")?;
    let doc: toml::Value = toml::from_str(&raw).context("parse root Cargo.toml")?;
    let members = doc
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
        .context("missing [workspace].members in root Cargo.toml")?;

    let mut names = Vec::with_capacity(members.len());
    for entry in members {
        let rel = entry
            .as_str()
            .context("non-string member in [workspace].members")?;
        let manifest_path = root.join(rel).join("Cargo.toml");
        let member_raw = std::fs::read_to_string(&manifest_path)
            .with_context(|| format!("read member manifest {}", manifest_path.display()))?;
        let member_doc: toml::Value = toml::from_str(&member_raw)
            .with_context(|| format!("parse member manifest {}", manifest_path.display()))?;
        let pkg_name = member_doc
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .with_context(|| format!("missing [package].name in {}", manifest_path.display()))?;
        names.push(pkg_name.to_string());
    }
    Ok(names)
}

/// Packaging identity read from `config/yezi.toml` SSOT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    /// `[app].identifier` (base application identifier, e.g. `com.yezi.app`).
    pub identifier: String,
    /// Active release channel for this packaging run.
    pub channel: ReleaseChannel,
    /// `[site].web_base_url`.
    pub homepage: String,
    /// `[network].default_mirror_url`, normalized with a trailing `/` so it can prefix URLs.
    pub mirror_prefix: String,
}

impl AppIdentity {
    /// Data-directory and bundle identifier; `preview` appends `.preview` so preview installs,
    /// macOS LaunchServices registration, and uninstallers stay isolated from `stable`.
    pub fn effective_identifier(&self) -> String {
        self.channel.effective_identifier(&self.identifier)
    }

    /// Display / install-folder / Windows uninstall & Run key name for this channel.
    pub fn product_name(&self) -> &'static str {
        self.channel.product_name()
    }

    /// Artifact filename prefix (no spaces) so preview and stable installers never collide.
    pub fn artifact_prefix(&self) -> &'static str {
        self.channel.artifact_prefix()
    }

    /// Registry manufacturer derived from the second identifier segment (`com.yezi.app` -> `yezi`).
    pub fn manufacturer(&self) -> &str {
        self.identifier
            .split('.')
            .nth(1)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.identifier)
    }
}

fn read_config_doc(root: &Path) -> Result<toml::Value> {
    let path = root.join("config/yezi.toml");
    let raw = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    toml::from_str(&raw).with_context(|| format!("parse {}", path.display()))
}

fn config_str<'a>(doc: &'a toml::Value, section: &str, key: &str) -> Option<&'a str> {
    doc.get(section)
        .and_then(|s| s.get(key))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_channel(raw: &str) -> Result<ReleaseChannel> {
    ReleaseChannel::parse(raw)
        .ok_or_else(|| anyhow::anyhow!("unsupported [app].channel in yezi.toml: {raw}"))
}

/// Parse packaging identity from `yezi.toml` text.
///
/// A missing `[app].channel` resolves to [`ReleaseChannel::default`], the same baseline
/// `AppConfig` uses; bundle and release commands then override it with `--channel`.
pub fn parse_app_identity(doc: &toml::Value) -> Result<AppIdentity> {
    let channel = config_str(doc, "app", "channel")
        .map(parse_channel)
        .transpose()?
        .unwrap_or_default();
    let identifier = config_str(doc, "app", "identifier")
        .unwrap_or(DEFAULT_IDENTIFIER)
        .to_string();
    let homepage = config_str(doc, "site", "web_base_url")
        .context("missing [site].web_base_url in yezi.toml")?
        .trim_end_matches('/')
        .to_string();
    let mirror = config_str(doc, "network", "default_mirror_url")
        .context("missing [network].default_mirror_url in yezi.toml")?;
    let mirror_prefix = format!("{}/", mirror.trim_end_matches('/'));
    Ok(AppIdentity {
        identifier,
        channel,
        homepage,
        mirror_prefix,
    })
}

/// Read packaging identity (`[app]`, `[site]`, `[network]`) from `config/yezi.toml`.
pub fn app_identity(root: &Path) -> Result<AppIdentity> {
    parse_app_identity(&read_config_doc(root)?)
}

/// Run a command inheriting stdio and failing on non-zero exit.
pub fn run_checked(cmd: &mut Command, label: &str) -> Result<()> {
    let status = cmd
        .stdin(Stdio::null())
        .status()
        .with_context(|| format!("failed to spawn {label}"))?;
    if !status.success() {
        bail!("{label} exited with status {status}");
    }
    Ok(())
}

/// Run a command and capture trimmed stdout.
pub fn run_capture(cmd: &mut Command, label: &str) -> Result<String> {
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("failed to spawn {label}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("{label} failed ({}): {}", out.status, stderr.trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    fn identity(channel: &str) -> AppIdentity {
        let doc: toml::Value = toml::from_str(&format!(
            r#"
[app]
identifier = "com.yezi.app"
channel = "{channel}"
[site]
web_base_url = "https://yezi-web.pages.dev/"
[network]
default_mirror_url = "https://gh-proxy.com"
"#
        ))
        .expect("parse");
        parse_app_identity(&doc).expect("identity")
    }

    #[test]
    fn preview_and_stable_use_isolated_data_identifiers_and_tauri_manufacturer() {
        let preview = identity("preview");
        assert_eq!(preview.effective_identifier(), "com.yezi.app.preview");
        assert_eq!(preview.manufacturer(), "yezi");

        let stable = identity("stable");
        assert_eq!(stable.effective_identifier(), "com.yezi.app");
        assert_eq!(stable.manufacturer(), "yezi");
        assert_eq!(stable.homepage, "https://yezi-web.pages.dev");
        assert_eq!(stable.mirror_prefix, "https://gh-proxy.com/");
    }

    #[test]
    fn bundled_defaults_provide_packaging_identity() {
        let root = repo_root().expect("repo root");
        let id = app_identity(&root).expect("identity from bundled defaults");
        assert_eq!(id.identifier, "com.yezi.app");
        assert!(id.homepage.starts_with("https://"));
        assert!(id.mirror_prefix.starts_with("https://") && id.mirror_prefix.ends_with('/'));
    }
}
