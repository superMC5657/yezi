use crate::workspace::{repo_root, ReleaseChannel};
use anyhow::{bail, Context, Result};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ChannelArg {
    Preview,
    Stable,
}

impl From<ChannelArg> for ReleaseChannel {
    fn from(value: ChannelArg) -> Self {
        match value {
            ChannelArg::Preview => ReleaseChannel::Preview,
            ChannelArg::Stable => ReleaseChannel::Stable,
        }
    }
}

#[derive(Debug, Args)]
pub struct LatestJsonArgs {
    /// Application display name (e.g., YeZi).
    #[arg(long)]
    pub name: String,
    /// GitHub releases repository (`owner/repo`).
    #[arg(long)]
    pub repo: String,
    /// Release tag (e.g., `gpui-v0.2.4` or `v0.2.4`).
    #[arg(long)]
    pub tag: String,
    /// JSON array of `{ target, file, dir? }` entries.
    #[arg(long)]
    pub assets: String,
    /// Optional JSON array of `{ platform, arch, kind, file, dir? }` entries.
    #[arg(long)]
    pub downloads: Option<String>,
    /// Artifacts root directory.
    #[arg(long, default_value = ".")]
    pub dir: PathBuf,
    /// Single output file path (when omitted, writes channel pair `latest*.json` & `latest*-cn.json` under `--dir`).
    #[arg(long)]
    pub output: Option<PathBuf>,
    /// URL acceleration prefix (defaults to `https://gh-proxy.com/`; pass empty string for direct URLs).
    #[arg(long)]
    pub proxy_prefix: Option<String>,
    /// Include extended fields (`name`, `size`, `sha256`, `downloads`).
    #[arg(long)]
    pub extended: bool,
    /// Target release channel (`preview` -> `latest-preview*.json`, `stable` -> `latest*.json`).
    #[arg(long, value_enum, default_value_t = ChannelArg::Preview)]
    pub channel: ChannelArg,
    /// Optional RFC3339 timestamp override for deterministic snapshot testing.
    #[arg(long, hide = true)]
    pub pub_date: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct AssetInput {
    pub target: String,
    pub file: String,
    #[serde(default)]
    pub dir: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DownloadInput {
    pub platform: String,
    pub arch: String,
    pub kind: String,
    pub file: String,
    #[serde(default)]
    pub dir: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LatestManifest {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub platforms: BTreeMap<String, PlatformEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloads: Option<Vec<DownloadEntry>>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlatformEntry {
    pub signature: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadEntry {
    pub platform: String,
    pub arch: String,
    pub kind: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub url: String,
}

pub fn run(args: LatestJsonArgs) -> Result<()> {
    if args.repo.contains('<') || args.repo.contains('>') {
        bail!(
            "--repo still contains placeholder '{}'; replace with real owner/repo",
            args.repo
        );
    }

    let root = repo_root().unwrap_or_else(|_| PathBuf::from("."));
    let artifacts_dir = if args.dir.is_absolute() {
        args.dir.clone()
    } else {
        let cwd_path = std::env::current_dir()?.join(&args.dir);
        if cwd_path.exists() {
            cwd_path
        } else {
            root.join(&args.dir)
        }
    };

    let assets: Vec<AssetInput> =
        serde_json::from_str(&args.assets).context("parse --assets JSON")?;
    if assets.is_empty() {
        bail!("--assets must be a non-empty JSON array");
    }

    let downloads: Vec<DownloadInput> = match args.downloads.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(raw).context("parse --downloads JSON")?
        }
        _ => Vec::new(),
    };

    let pub_date = match args.pub_date {
        Some(ts) => ts,
        None => OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .context("format UTC timestamp")?,
    };

    if let Some(output) = args.output {
        let prefix = args
            .proxy_prefix
            .as_deref()
            .unwrap_or("https://gh-proxy.com/");
        let manifest = build_manifest(
            &args.name,
            &args.repo,
            &args.tag,
            &assets,
            &downloads,
            &artifacts_dir,
            prefix,
            args.extended,
            &pub_date,
        )?;
        write_manifest_file(&output, &manifest)?;
        print_summary(&output, &manifest);
    } else {
        let channel: ReleaseChannel = args.channel.into();
        let (direct_name, cn_name) = manifest_filenames(channel);
        let direct_path = artifacts_dir.join(direct_name);
        let cn_path = artifacts_dir.join(cn_name);

        let direct = build_manifest(
            &args.name,
            &args.repo,
            &args.tag,
            &assets,
            &downloads,
            &artifacts_dir,
            "",
            args.extended,
            &pub_date,
        )?;
        let cn = build_manifest(
            &args.name,
            &args.repo,
            &args.tag,
            &assets,
            &downloads,
            &artifacts_dir,
            args.proxy_prefix
                .as_deref()
                .unwrap_or("https://gh-proxy.com/"),
            args.extended,
            &pub_date,
        )?;

        write_manifest_file(&direct_path, &direct)?;
        print_summary(&direct_path, &direct);
        write_manifest_file(&cn_path, &cn)?;
        print_summary(&cn_path, &cn);
    }

    Ok(())
}

pub fn manifest_filenames(channel: ReleaseChannel) -> (&'static str, &'static str) {
    match channel {
        ReleaseChannel::Preview => ("latest-preview.json", "latest-preview-cn.json"),
        ReleaseChannel::Stable => ("latest.json", "latest-cn.json"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_manifest(
    name: &str,
    repo: &str,
    tag: &str,
    assets: &[AssetInput],
    downloads: &[DownloadInput],
    dir: &Path,
    proxy_prefix: &str,
    extended: bool,
    pub_date: &str,
) -> Result<LatestManifest> {
    let build_asset_url = |file: &str| {
        format!(
            "{proxy_prefix}https://github.com/{repo}/releases/download/{tag}/{}",
            urlencoding::encode(file)
        )
    };

    let mut platforms = BTreeMap::new();
    for asset in assets {
        if asset.target.trim().is_empty() || asset.file.trim().is_empty() {
            continue;
        }
        let sub_dir = asset.dir.as_deref().unwrap_or(&asset.target);
        let asset_path = dir.join(sub_dir).join(&asset.file);
        let sig_path = dir.join(sub_dir).join(format!("{}.sig", asset.file));

        let signature = std::fs::read_to_string(&sig_path)
            .with_context(|| format!("missing signature file {}", sig_path.display()))?
            .trim()
            .to_string();
        let url = build_asset_url(&asset.file);

        let entry = if extended {
            let (size, sha256) = read_file_meta(&asset_path)?;
            PlatformEntry {
                signature,
                url,
                name: Some(asset.file.clone()),
                size: Some(size),
                sha256: Some(sha256),
            }
        } else {
            PlatformEntry {
                signature,
                url,
                name: None,
                size: None,
                sha256: None,
            }
        };
        platforms.insert(asset.target.clone(), entry);
    }

    if platforms.is_empty() {
        bail!("no valid platform artifacts found");
    }

    let download_entries = if extended && !downloads.is_empty() {
        let mut list = Vec::with_capacity(downloads.len());
        for d in downloads {
            let sub_dir = d.dir.as_deref().unwrap_or("");
            let file_path = dir.join(sub_dir).join(&d.file);
            let (size, sha256) = read_file_meta(&file_path)?;
            list.push(DownloadEntry {
                platform: d.platform.clone(),
                arch: d.arch.clone(),
                kind: d.kind.clone(),
                name: d.file.clone(),
                size,
                sha256,
                url: build_asset_url(&d.file),
            });
        }
        Some(list)
    } else {
        None
    };

    let version = normalize_tag_version(tag);
    Ok(LatestManifest {
        version,
        notes: format!("{name} {tag}"),
        pub_date: pub_date.to_string(),
        platforms,
        downloads: download_entries,
    })
}

pub fn normalize_tag_version(tag: &str) -> String {
    let trimmed = tag.trim();
    trimmed
        .strip_prefix("gpui-v")
        .or_else(|| trimmed.strip_prefix('v'))
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .to_string()
}

fn read_file_meta(path: &Path) -> Result<(u64, String)> {
    let bytes =
        std::fs::read(path).with_context(|| format!("missing artifact file {}", path.display()))?;
    let size = bytes.len() as u64;
    let sha256 = hex::encode(Sha256::digest(&bytes));
    Ok((size, sha256))
}

fn write_manifest_file(path: &Path, manifest: &LatestManifest) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let json = serde_json::to_string_pretty(manifest)?;
    std::fs::write(path, json)?;
    Ok(())
}

fn print_summary(path: &Path, manifest: &LatestManifest) {
    println!("Generated {}:", path.display());
    for (target, entry) in &manifest.platforms {
        println!("  {target} -> {}", entry.url);
    }
}
