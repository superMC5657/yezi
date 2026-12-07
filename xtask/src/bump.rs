use crate::workspace::{repo_root, workspace_version, WORKSPACE_PACKAGES};
use anyhow::{bail, Context, Result};
use clap::Args;
use semver::Version;
use std::path::Path;
use toml_edit::DocumentMut;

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
    pub cargo_toml_changed: bool,
    pub cargo_lock_changed: bool,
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
    println!(
        "  {} Cargo.toml: {} -> {}",
        if plan.cargo_toml_changed { "✎" } else { "=" },
        plan.current,
        plan.next
    );
    println!(
        "  {} Cargo.lock: {} -> {}",
        if plan.cargo_lock_changed { "✎" } else { "=" },
        plan.current,
        plan.next
    );

    if args.dry_run {
        return Ok(());
    }

    if plan.cargo_toml_changed {
        std::fs::write(root.join("Cargo.toml"), &plan.cargo_toml_updated)
            .context("write root Cargo.toml")?;
    }
    if plan.cargo_lock_changed {
        std::fs::write(root.join("Cargo.lock"), &plan.cargo_lock_updated)
            .context("write Cargo.lock")?;
    }

    // Re-read to verify consistency
    let verified = workspace_version(&root)?;
    if verified != plan.next {
        bail!(
            "post-write verification failed: expected {}, got {verified}",
            plan.next
        );
    }
    println!("Updated Cargo.toml and Cargo.lock to {}", plan.next);
    Ok(())
}

pub fn plan_bump(root: &Path, args: &BumpArgs) -> Result<BumpPlan> {
    let current = workspace_version(root)?;
    let next = resolve_next_version(&current, args)?;

    let cargo_toml_path = root.join("Cargo.toml");
    let cargo_toml_raw =
        std::fs::read_to_string(&cargo_toml_path).context("read root Cargo.toml")?;
    let cargo_toml_updated = update_workspace_cargo_toml(&cargo_toml_raw, &next)?;
    let cargo_toml_changed = cargo_toml_updated != cargo_toml_raw;

    let cargo_lock_path = root.join("Cargo.lock");
    let cargo_lock_raw = std::fs::read_to_string(&cargo_lock_path).context("read Cargo.lock")?;
    let cargo_lock_updated = update_cargo_lock(&cargo_lock_raw, &next, WORKSPACE_PACKAGES)?;
    let cargo_lock_changed = cargo_lock_updated != cargo_lock_raw;

    Ok(BumpPlan {
        current,
        next,
        cargo_toml_updated,
        cargo_lock_updated,
        cargo_toml_changed,
        cargo_lock_changed,
    })
}

pub fn resolve_next_version(current: &str, args: &BumpArgs) -> Result<String> {
    if let Some(explicit) = args.version.as_deref() {
        let trimmed = explicit.trim();
        Version::parse(trimmed).with_context(|| format!("invalid SemVer version '{trimmed}'"))?;
        return Ok(trimmed.to_string());
    }

    let parsed = Version::parse(current.trim())
        .with_context(|| format!("cannot parse current workspace version '{current}'"))?;
    let next = if args.major {
        Version::new(parsed.major + 1, 0, 0)
    } else if args.minor {
        Version::new(parsed.major, parsed.minor + 1, 0)
    } else if args.patch {
        Version::new(parsed.major, parsed.minor, parsed.patch + 1)
    } else {
        bail!("specify a version or one of --patch / --minor / --major");
    };
    Ok(next.to_string())
}

pub fn update_workspace_cargo_toml(raw: &str, next: &str) -> Result<String> {
    let mut doc: DocumentMut = raw.parse().context("parse Cargo.toml with toml_edit")?;
    let pkg = doc
        .get_mut("workspace")
        .and_then(|w| w.get_mut("package"))
        .and_then(|p| p.as_table_mut())
        .context("missing [workspace.package] table in Cargo.toml")?;
    pkg["version"] = toml_edit::value(next);
    Ok(doc.to_string())
}

pub fn update_cargo_lock(raw: &str, next: &str, packages: &[&str]) -> Result<String> {
    let line_ending = if raw.contains("\r\n") { "\r\n" } else { "\n" };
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
            let has_newline = segment.ends_with('\n');
            out.push_str(&format!("version = \"{next}\""));
            if has_newline {
                out.push_str(line_ending);
            }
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
