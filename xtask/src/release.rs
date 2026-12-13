use crate::latest_json::ChannelArg;
use crate::workspace::{
    repo_root, run_capture, run_checked, workspace_version, ReleaseChannel,
    ReleaseChannelPackagingExt,
};
use anyhow::{bail, Context, Result};
use clap::Args;
use serde::Deserialize;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[derive(Debug, Args)]
pub struct ReleaseArgs {
    /// Preflight branch, working tree, tag availability, and CI status without pushing a tag.
    #[arg(long)]
    pub dry_run: bool,
    /// Release channel to tag: `preview` pushes `gpui-v*` (GPUI, `release-gpui.yml`), `stable` pushes
    /// `v*` (Tauri, `release-tauri.yml`).
    #[arg(long, value_enum, default_value_t = ChannelArg::Preview)]
    pub channel: ChannelArg,
    /// Override branch check (defaults to `main` for both channels in the unified workspace).
    #[arg(long)]
    pub branch: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhRunListItem {
    #[serde(rename = "databaseId")]
    database_id: u64,
    url: String,
    event: String,
    #[serde(rename = "headBranch")]
    head_branch: Option<String>,
    #[serde(rename = "headSha")]
    head_sha: String,
}

#[derive(Debug, Deserialize)]
struct GhRunView {
    status: String,
    conclusion: Option<String>,
}

pub fn run(args: ReleaseArgs) -> Result<()> {
    let root = repo_root()?;
    let channel: ReleaseChannel = args.channel.into();
    let version = workspace_version(&root)?;
    let tag = format!("{}{}", channel.tag_prefix(), version);

    ensure_gh_authenticated(&root)?;
    let repo = resolve_github_repo(&root)?;

    let expected_branch = args.branch.as_deref().unwrap_or("main");
    let current_branch = run_capture(
        Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "--abbrev-ref", "HEAD"]),
        "git rev-parse --abbrev-ref HEAD",
    )?;
    if current_branch != expected_branch {
        bail!(
            "release for {} channel must run from branch '{expected_branch}', current is '{current_branch}'",
            channel.as_str()
        );
    }

    let status = run_capture(
        Command::new("git")
            .current_dir(&root)
            .args(["status", "--porcelain"]),
        "git status --porcelain",
    )?;
    if !status.is_empty() {
        bail!("working tree has uncommitted changes; commit or stash before releasing:\n{status}");
    }

    let unpushed = run_capture(
        Command::new("git")
            .current_dir(&root)
            .args(["log", "@{u}..HEAD", "--oneline"]),
        "git log @{u}..HEAD",
    )
    .unwrap_or_default();
    if !unpushed.is_empty() {
        if args.dry_run {
            println!("[dry-run] Unpushed local commits:\n{unpushed}");
        } else {
            println!("Pushing local commits to origin/{current_branch}...");
            run_checked(
                Command::new("git")
                    .current_dir(&root)
                    .args(["push", "origin", &current_branch]),
                "git push",
            )?;
        }
    }

    let remote_tag = run_capture(
        Command::new("git").current_dir(&root).args([
            "ls-remote",
            "--tags",
            "origin",
            &format!("refs/tags/{tag}"),
        ]),
        "git ls-remote",
    )
    .unwrap_or_default();
    if !remote_tag.is_empty() {
        bail!("remote tag '{tag}' already exists; run `cargo xtask bump --patch` first");
    }

    let head_sha = run_capture(
        Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "HEAD"]),
        "git rev-parse HEAD",
    )?;

    println!("==================================================");
    println!(
        "Target tag:    {tag}{}",
        if args.dry_run { "  [DRY-RUN]" } else { "" }
    );
    println!(
        "Target commit: {} ({repo})",
        &head_sha[..8.min(head_sha.len())]
    );
    println!("Channel:       {}", channel.as_str());
    println!("==================================================");

    let (run_id, run_url) = wait_for_ci_run(&root, &repo, &current_branch, &head_sha)?;
    println!("CI run: {run_url}");

    let conclusion = poll_ci_completion(&root, &repo, run_id)?;
    if conclusion != "success" {
        bail!("CI gate failed (conclusion={conclusion}); aborting release without tagging. See {run_url}");
    }
    println!("CI gate passed (success).");

    if args.dry_run {
        println!("[dry-run] Preflight passed. No tag created or pushed.");
        return Ok(());
    }

    println!("Creating tag {tag}...");
    run_checked(
        Command::new("git").current_dir(&root).args([
            "tag",
            "-f",
            "-a",
            &tag,
            "-m",
            &format!("Release {tag}"),
        ]),
        "git tag",
    )?;
    println!("Pushing tag {tag} to origin...");
    run_checked(
        Command::new("git")
            .current_dir(&root)
            .args(["push", "origin", &tag]),
        "git push tag",
    )?;

    println!("Released {tag} -> https://github.com/{repo}/actions");
    Ok(())
}

fn ensure_gh_authenticated(root: &Path) -> Result<()> {
    run_capture(
        Command::new("gh").current_dir(root).arg("--version"),
        "gh --version",
    )
    .context("GitHub CLI (`gh`) is required")?;
    run_capture(
        Command::new("gh")
            .current_dir(root)
            .args(["auth", "status"]),
        "gh auth status",
    )
    .context("GitHub CLI is not authenticated; run `gh auth login`")?;
    Ok(())
}

fn resolve_github_repo(root: &Path) -> Result<String> {
    let remote = run_capture(
        Command::new("git")
            .current_dir(root)
            .args(["remote", "get-url", "origin"]),
        "git remote get-url origin",
    )?;
    parse_github_repo_from_remote(&remote)
        .with_context(|| format!("could not extract owner/repo from origin URL '{remote}'"))
}

pub fn parse_github_repo_from_remote(remote: &str) -> Option<String> {
    let trimmed = remote.trim().trim_end_matches(".git");
    if let Some(idx) = trimmed.find("github.com") {
        let rest = &trimmed[idx + "github.com".len()..];
        let cleaned = rest.trim_start_matches([':', '/']);
        let mut parts = cleaned.split('/');
        if let (Some(owner), Some(repo)) = (parts.next(), parts.next()) {
            if !owner.is_empty() && !repo.is_empty() {
                return Some(format!("{owner}/{repo}"));
            }
        }
    }
    None
}

fn select_release_run<'a>(
    items: &'a [GhRunListItem],
    branch: &str,
    sha: &str,
) -> Option<&'a GhRunListItem> {
    items.iter().find(|run| {
        run.head_branch.as_deref() == Some(branch)
            && run.head_sha == sha
            && matches!(run.event.as_str(), "push" | "workflow_dispatch")
    })
}

#[test]
fn release_requires_full_ci_for_the_release_branch_and_commit() {
    let runs: Vec<GhRunListItem> =
        serde_json::from_str(include_str!("../../tests/fixtures/release-ci.json")).unwrap();
    let selected = |items: &[GhRunListItem]| {
        select_release_run(items, "main", "abc").map(|run| run.database_id)
    };
    assert_eq!(selected(&runs[..4]), None);
    assert_eq!(selected(&runs), Some(5));
    assert_eq!(selected(&runs[5..]), Some(6));
}

fn wait_for_ci_run(root: &Path, repo: &str, branch: &str, head_sha: &str) -> Result<(u64, String)> {
    let start = Instant::now();
    let timeout = Duration::from_secs(90);
    while start.elapsed() < timeout {
        if let Ok(json_str) = run_capture(
            Command::new("gh").current_dir(root).args([
                "run",
                "list",
                "--repo",
                repo,
                "--commit",
                head_sha,
                "--branch",
                branch,
                "--workflow",
                "ci.yml",
                "--json",
                "databaseId,url,event,headBranch,headSha",
            ]),
            "gh run list",
        ) {
            if let Ok(items) = serde_json::from_str::<Vec<GhRunListItem>>(&json_str) {
                if let Some(first) = select_release_run(&items, branch, head_sha) {
                    return Ok((first.database_id, first.url.clone()));
                }
            }
        }
        sleep(Duration::from_secs(3));
    }
    bail!("no push or workflow_dispatch ci.yml run found for {branch} at {head_sha}");
}

/// Upper bound for waiting on the CI gate; the full `ci.yml` matrix finishes well within this.
const CI_COMPLETION_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// Consecutive `gh run view` failures tolerated (transient network/API errors) before giving up.
const CI_POLL_MAX_CONSECUTIVE_ERRORS: u32 = 5;

fn poll_ci_completion(root: &Path, repo: &str, run_id: u64) -> Result<String> {
    let started = Instant::now();
    let mut consecutive_errors = 0u32;
    loop {
        let polled = run_capture(
            Command::new("gh").current_dir(root).args([
                "run",
                "view",
                &run_id.to_string(),
                "--repo",
                repo,
                "--json",
                "status,conclusion",
            ]),
            "gh run view",
        )
        .and_then(|json_str| {
            serde_json::from_str::<GhRunView>(&json_str)
                .with_context(|| format!("parse gh run view output: {json_str}"))
        });
        match polled {
            Ok(view) => {
                consecutive_errors = 0;
                if view.status == "completed" {
                    return Ok(view.conclusion.unwrap_or_else(|| "unknown".to_string()));
                }
            }
            Err(err) => {
                consecutive_errors += 1;
                if consecutive_errors >= CI_POLL_MAX_CONSECUTIVE_ERRORS {
                    return Err(err.context(format!(
                        "gh run view failed {consecutive_errors} times in a row for run {run_id}"
                    )));
                }
                eprintln!("warning: gh run view failed ({consecutive_errors}/{CI_POLL_MAX_CONSECUTIVE_ERRORS}): {err:#}");
            }
        }
        if started.elapsed() >= CI_COMPLETION_TIMEOUT {
            bail!(
                "timed out after {} minutes waiting for CI run {run_id} to complete",
                CI_COMPLETION_TIMEOUT.as_secs() / 60
            );
        }
        sleep(Duration::from_secs(5));
    }
}
