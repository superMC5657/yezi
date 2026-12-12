use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const PRODUCT_NAME: &str = "YeZi";
/// Fallback identifier when `[app].identifier` is absent; mirrors `yezi-core` schema default.
pub const DEFAULT_IDENTIFIER: &str = "com.yezi.app";
pub const MAIN_BINARY_NAME: &str = "yezi";
pub const DEB_PACKAGE_NAME: &str = "ye-zi";
pub const COPYRIGHT: &str = "Copyright (c) superMC. Licensed under GPL-3.0-only.";
pub const WORKSPACE_PACKAGES: &[&str] = &[
    "yezi-model",
    "yezi-assets",
    "yezi-scanner",
    "yezi-net",
    "yezi-db",
    "yezi-desktop",
    "yezi-recommend",
    "yezi-catalog",
    "yezi-core",
    "yezi-gpui",
    "yezi-tauri",
    "xtask",
];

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
        if cur.join("Cargo.toml").is_file() && cur.join("config.toml").is_file() {
            return Ok(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    bail!("could not locate repository root containing Cargo.toml and config.toml");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseChannel {
    Preview,
    Stable,
}

impl ReleaseChannel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Stable => "stable",
        }
    }

    pub fn is_stable(self) -> bool {
        matches!(self, Self::Stable)
    }

    pub fn tag_prefix(self) -> &'static str {
        match self {
            Self::Preview => "gpui-v",
            Self::Stable => "v",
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

/// Packaging identity read from the root `config.toml` SSOT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    /// `[app].identifier` (base identifier shared with the Tauri v0.2.4 stable line).
    pub identifier: String,
    /// `[app].channel`.
    pub channel: ReleaseChannel,
    /// `[site].web_base_url`.
    pub homepage: String,
    /// `[network].default_mirror_url`, normalized with a trailing `/` so it can prefix URLs.
    pub mirror_prefix: String,
}

impl AppIdentity {
    /// Data-directory identifier; `preview` appends `.preview` exactly like `yezi-core`
    /// `AppConfig::effective_identifier`, so the uninstaller only touches its own channel.
    pub fn effective_identifier(&self) -> String {
        match self.channel {
            ReleaseChannel::Preview => format!("{}.preview", self.identifier),
            ReleaseChannel::Stable => self.identifier.clone(),
        }
    }

    /// Registry manufacturer derived the same way as `tauri-bundler` v2 (second identifier
    /// segment, `com.yezi.app` -> `yezi`), keeping `HKCU\Software\yezi\YeZi` stable across the
    /// Tauri -> GPUI upgrade.
    pub fn manufacturer(&self) -> &str {
        self.identifier
            .split('.')
            .nth(1)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.identifier)
    }
}

fn read_config_doc(root: &Path) -> Result<toml::Value> {
    let raw = std::fs::read_to_string(root.join("config.toml")).context("read root config.toml")?;
    toml::from_str(&raw).context("parse root config.toml")
}

fn config_str<'a>(doc: &'a toml::Value, section: &str, key: &str) -> Option<&'a str> {
    doc.get(section)
        .and_then(|s| s.get(key))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_channel(raw: &str) -> Result<ReleaseChannel> {
    if raw.eq_ignore_ascii_case("stable") {
        Ok(ReleaseChannel::Stable)
    } else if raw.eq_ignore_ascii_case("preview") {
        Ok(ReleaseChannel::Preview)
    } else {
        bail!("unsupported [app].channel in config.toml: {raw}");
    }
}

/// Parse packaging identity from `config.toml` text.
pub fn parse_app_identity(doc: &toml::Value) -> Result<AppIdentity> {
    let channel = parse_channel(config_str(doc, "app", "channel").unwrap_or("preview"))?;
    let identifier = config_str(doc, "app", "identifier")
        .unwrap_or(DEFAULT_IDENTIFIER)
        .to_string();
    let homepage = config_str(doc, "site", "web_base_url")
        .context("missing [site].web_base_url in config.toml")?
        .trim_end_matches('/')
        .to_string();
    let mirror = config_str(doc, "network", "default_mirror_url")
        .context("missing [network].default_mirror_url in config.toml")?;
    let mirror_prefix = format!("{}/", mirror.trim_end_matches('/'));
    Ok(AppIdentity {
        identifier,
        channel,
        homepage,
        mirror_prefix,
    })
}

/// Read packaging identity (`[app]`, `[site]`, `[network]`) from root `config.toml`.
pub fn app_identity(root: &Path) -> Result<AppIdentity> {
    parse_app_identity(&read_config_doc(root)?)
}

/// Read `[app].channel` from root `config.toml`.
pub fn active_channel(root: &Path) -> Result<ReleaseChannel> {
    let doc = read_config_doc(root)?;
    parse_channel(config_str(&doc, "app", "channel").unwrap_or("preview"))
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
    fn repo_config_toml_provides_packaging_identity() {
        let root = repo_root().expect("repo root");
        let id = app_identity(&root).expect("identity from config.toml");
        assert_eq!(id.identifier, "com.yezi.app");
        assert!(id.homepage.starts_with("https://"));
        assert!(id.mirror_prefix.starts_with("https://") && id.mirror_prefix.ends_with('/'));
    }
}
