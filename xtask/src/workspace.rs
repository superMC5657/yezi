use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const PRODUCT_NAME: &str = "YeZi";
pub const BUNDLE_ID: &str = "com.yezi.app";
pub const MANUFACTURER: &str = "superMC";
pub const MAIN_BINARY_NAME: &str = "yezi";
pub const DEB_PACKAGE_NAME: &str = "ye-zi";
pub const HOMEPAGE: &str = "https://yezi-web.pages.dev";
pub const COPYRIGHT: &str = "Copyright (c) superMC. Licensed under GPL-3.0-only.";
pub const WORKSPACE_PACKAGES: &[&str] = &["yezi-core", "yezi-gpui", "xtask"];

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

/// Read `[app].channel` from root `config.toml`.
pub fn active_channel(root: &Path) -> Result<ReleaseChannel> {
    let raw = std::fs::read_to_string(root.join("config.toml")).context("read root config.toml")?;
    let doc: toml::Value = toml::from_str(&raw).context("parse root config.toml")?;
    let ch = doc
        .get("app")
        .and_then(|a| a.get("channel"))
        .and_then(|c| c.as_str())
        .unwrap_or("preview")
        .trim();
    if ch.eq_ignore_ascii_case("stable") {
        Ok(ReleaseChannel::Stable)
    } else if ch.eq_ignore_ascii_case("preview") {
        Ok(ReleaseChannel::Preview)
    } else {
        bail!("unsupported [app].channel in config.toml: {ch}");
    }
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
