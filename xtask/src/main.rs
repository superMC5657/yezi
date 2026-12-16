mod bump;
mod bundle;
mod icons;
mod latest_json;
mod release;
mod sign;
mod workspace;

#[cfg(test)]
mod tests;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "xtask",
    about = "Pure-Rust packaging and release tasks for YeZi"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Bake brand icons (PNGs, multi-size icon.ico, icon.icns) from assets/brand SVGs into assets/brand/icons/.
    Icons(icons::IconsArgs),
    /// Sign an artifact with TAURI_SIGNING_PRIVATE_KEY (base64 minisign secret key).
    Sign(sign::SignArgs),
    /// Build and package native installers/archives for Windows, macOS, or Linux.
    Bundle(bundle::BundleArgs),
    /// Generate latest*.json and latest*-cn.json updater/download manifests.
    LatestJson(latest_json::LatestJsonArgs),
    /// Synchronize version across package.json, Cargo.toml, Cargo.lock, and tauri.conf.json.
    Bump(bump::BumpArgs),
    /// Verify branch, clean tree, and CI status, then tag and push a release.
    Release(release::ReleaseArgs),
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Icons(args) => icons::run(args),
        Commands::Sign(args) => sign::run(args),
        Commands::Bundle(args) => bundle::run(args),
        Commands::LatestJson(args) => latest_json::run(args),
        Commands::Bump(args) => bump::run(args),
        Commands::Release(args) => release::run(args),
    }
}
