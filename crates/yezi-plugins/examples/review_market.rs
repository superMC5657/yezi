//! Offline release review. Public keys come from the reviewer, never the index.
use std::{env, fs, path::PathBuf, process::ExitCode};
use yezi_plugins::{Error, Policy, Result};

fn audit() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if !(4..=5).contains(&args.len()) {
        eprintln!(
            "review_market <directory> <index URL> <root key> <official key or -> [previous index]"
        );
        return Err(Error::InvalidInput);
    }
    let dir = PathBuf::from(&args[0]);
    let policy = Policy::default().isolated_market(
        &args[1],
        &args[2],
        if args[3] == "-" { "" } else { &args[3] },
    )?;
    let previous = args.get(4).map(fs::read).transpose()?;
    let signed = fs::read(dir.join("index.json"))?;
    let packages = policy.review_market(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/plugins"),
        &dir,
        &signed,
        previous.as_deref(),
        yezi_model::now_secs() as u64,
    )?;
    println!(
        "{}",
        serde_json::to_string_pretty(&packages).map_err(|_| Error::InvalidPackage)?
    );
    Ok(())
}

fn main() -> ExitCode {
    match audit() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Market review failed ({error:?})");
            ExitCode::FAILURE
        }
    }
}
