use crate::workspace::{discover_workspace_packages, repo_root, workspace_version};
use anyhow::{bail, Context, Result};
use clap::Args;
use semver::Version;
use std::path::Path;
use toml_edit::ImDocument;

const TAURI_CONFIG: &str = "apps/tauri/src-tauri/tauri.conf.json";

#[derive(Debug, Args)]
pub struct BumpArgs {
    /// Explicit SemVer version (e.g., `0.2.5` or `0.3.0-preview.1`).
    pub version: Option<String>,
    /// Increment patch version.
    #[arg(long, conflicts_with_all = ["minor", "major", "version"])]
    pub patch: bool,
    /// Increment minor version.
    #[arg(long, conflicts_with_all = ["patch", "major", "version"])]
    pub minor: bool,
    /// Increment major version.
    #[arg(long, conflicts_with_all = ["patch", "minor", "version"])]
    pub major: bool,
    /// Preview planned changes without writing to disk.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BumpPlan {
    pub current: String,
    pub next: String,
    pub cargo_toml_updated: String,
    pub cargo_lock_updated: String,
    pub package_json_updated: String,
    pub tauri_conf_updated: String,
    pub cargo_toml_changed: bool,
    pub cargo_lock_changed: bool,
    pub package_json_changed: bool,
    pub tauri_conf_changed: bool,
}

pub fn run(args: BumpArgs) -> Result<()> {
    let root = repo_root()?;
    let plan = plan_bump(&root, &args)?;

    println!(
        "Version {} -> {}{}",
        plan.current,
        plan.next,
        if args.dry_run {
            "  (dry-run, no files modified)"
        } else {
            ""
        }
    );
    for (label, changed) in [
        ("package.json", plan.package_json_changed),
        ("Cargo.toml", plan.cargo_toml_changed),
        ("Cargo.lock", plan.cargo_lock_changed),
        (TAURI_CONFIG, plan.tauri_conf_changed),
    ] {
        println!(
            "  {} {label}: {} -> {}",
            if changed { "✎" } else { "=" },
            plan.current,
            plan.next
        );
    }

    if args.dry_run {
        return Ok(());
    }

    if plan.package_json_changed {
        std::fs::write(root.join("package.json"), &plan.package_json_updated)
            .context("write package.json")?;
    }
    if plan.cargo_toml_changed {
        std::fs::write(root.join("Cargo.toml"), &plan.cargo_toml_updated)
            .context("write root Cargo.toml")?;
    }
    if plan.cargo_lock_changed {
        std::fs::write(root.join("Cargo.lock"), &plan.cargo_lock_updated)
            .context("write Cargo.lock")?;
    }
    if plan.tauri_conf_changed {
        std::fs::write(root.join(TAURI_CONFIG), &plan.tauri_conf_updated)
            .with_context(|| format!("write {TAURI_CONFIG}"))?;
    }

    let verified = workspace_version(&root)?;
    if verified != plan.next {
        bail!(
            "post-write verification failed: expected {}, got {verified}",
            plan.next
        );
    }
    println!(
        "Updated package.json, Cargo.toml, Cargo.lock, and {TAURI_CONFIG} to {}",
        plan.next
    );
    Ok(())
}

pub fn plan_bump(root: &Path, args: &BumpArgs) -> Result<BumpPlan> {
    let current = workspace_version(root)?;
    let next = resolve_next_version(&current, args)?;
    let packages = discover_workspace_packages(root)?;
    let pkg_refs: Vec<&str> = packages.iter().map(String::as_str).collect();

    let cargo_toml_raw =
        std::fs::read_to_string(root.join("Cargo.toml")).context("read root Cargo.toml")?;
    let cargo_toml_updated = update_workspace_cargo_toml(&cargo_toml_raw, &next)?;
    let cargo_toml_changed = cargo_toml_updated != cargo_toml_raw;

    let cargo_lock_raw =
        std::fs::read_to_string(root.join("Cargo.lock")).context("read Cargo.lock")?;
    let cargo_lock_updated = update_cargo_lock(&cargo_lock_raw, &next, &pkg_refs)?;
    let cargo_lock_changed = cargo_lock_updated != cargo_lock_raw;

    let package_json_raw =
        std::fs::read_to_string(root.join("package.json")).context("read package.json")?;
    let package_json_updated = update_json_top_version(&package_json_raw, &next)?;
    let package_json_changed = package_json_updated != package_json_raw;

    let tauri_conf_raw = std::fs::read_to_string(root.join(TAURI_CONFIG))
        .with_context(|| format!("read {TAURI_CONFIG}"))?;
    let tauri_conf_updated = update_json_top_version(&tauri_conf_raw, &next)?;
    let tauri_conf_changed = tauri_conf_updated != tauri_conf_raw;

    Ok(BumpPlan {
        current,
        next,
        cargo_toml_updated,
        cargo_lock_updated,
        package_json_updated,
        tauri_conf_updated,
        cargo_toml_changed,
        cargo_lock_changed,
        package_json_changed,
        tauri_conf_changed,
    })
}

pub fn update_json_top_version(raw: &str, next: &str) -> Result<String> {
    let mut replaced = false;
    let mut out = String::with_capacity(raw.len() + 16);
    for segment in raw.split_inclusive('\n') {
        if !replaced {
            let trimmed = segment.trim_start();
            if let Some(after_key) = trimmed.strip_prefix("\"version\"") {
                if let Some(colon_idx) = after_key.find(':') {
                    let after_colon = &after_key[colon_idx + 1..];
                    if let Some(q1) = after_colon.find('"') {
                        let rest = &after_colon[q1 + 1..];
                        if let Some(q2) = rest.find('"') {
                            let prefix_len = segment.len() - rest.len();
                            out.push_str(&segment[..prefix_len]);
                            out.push_str(next);
                            out.push_str(&rest[q2..]);
                            replaced = true;
                            continue;
                        }
                    }
                }
            }
        }
        out.push_str(segment);
    }
    if !replaced {
        bail!("could not locate top-level \"version\" field in JSON");
    }
    Ok(out)
}

pub fn resolve_next_version(current: &str, args: &BumpArgs) -> Result<String> {
    if let Some(explicit) = args.version.as_deref() {
        let trimmed = explicit.trim();
        Version::parse(trimmed).with_context(|| format!("invalid SemVer version '{trimmed}'"))?;
        return Ok(trimmed.to_string());
    }

    let parsed = Version::parse(current.trim())
        .with_context(|| format!("cannot parse current workspace version '{current}'"))?;
    let increment = |value: u64| value.checked_add(1).context("version component overflow");
    let next = if args.major {
        Version::new(increment(parsed.major)?, 0, 0)
    } else if args.minor {
        Version::new(parsed.major, increment(parsed.minor)?, 0)
    } else if args.patch {
        Version::new(parsed.major, parsed.minor, increment(parsed.patch)?)
    } else {
        bail!("specify a version or one of --patch / --minor / --major");
    };
    Ok(next.to_string())
}

pub fn update_workspace_cargo_toml(raw: &str, next: &str) -> Result<String> {
    // Replace the literal only: serializing the entire document normalizes CRLF and comments.
    let doc = ImDocument::parse(raw).context("parse Cargo.toml with toml_edit")?;
    let span = doc
        .get("workspace")
        .and_then(|w| w.get("package"))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.span())
        .context("missing [workspace.package].version in Cargo.toml")?;
    let mut out = raw.to_owned();
    out.replace_range(span, &format!("\"{next}\""));
    Ok(out)
}

pub fn update_cargo_lock(raw: &str, next: &str, packages: &[&str]) -> Result<String> {
    let mut out = String::with_capacity(raw.len());
    let mut in_target_pkg = false;
    let mut updated_count = 0usize;

    for segment in raw.split_inclusive('\n') {
        let trimmed = segment.trim_end_matches(['\r', '\n']);
        if trimmed == "[[package]]" {
            in_target_pkg = false;
            out.push_str(segment);
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("name = \"") {
            if let Some(name) = rest.strip_suffix('"') {
                in_target_pkg = packages.contains(&name);
            }
            out.push_str(segment);
            continue;
        }
        if in_target_pkg && trimmed.starts_with("version = \"") {
            out.push_str(&format!("version = \"{next}\""));
            out.push_str(&segment[trimmed.len()..]);
            in_target_pkg = false;
            updated_count += 1;
            continue;
        }
        out.push_str(segment);
    }

    if updated_count != packages.len() {
        bail!(
            "expected to update {} workspace packages in Cargo.lock ({packages:?}), updated {updated_count}",
            packages.len()
        );
    }
    Ok(out)
}
