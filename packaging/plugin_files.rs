//! Shared build-time consistency check for Tauri resources and GPUI bundles.
use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::Path,
};

pub fn read(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let cfg: toml::Value = toml::from_str(&fs::read_to_string(root.join("config/yezi.toml"))?)?;
    let pin = cfg["plugins"]["bundled_index_sha256"]
        .as_str()
        .context("plugin index pin")?;
    let dir = root.join("assets/plugins");
    ensure!(
        dir.symlink_metadata()?.is_dir() && dir.join("index.json").symlink_metadata()?.is_file(),
        "invalid plugin resources"
    );
    let index = fs::read(dir.join("index.json")).context("missing plugin index")?;
    let manifest_limit = u64::try_from(
        cfg["plugins"]["manifest_bytes"]
            .as_integer()
            .context("plugin manifest size")?,
    )?;
    ensure!(
        format!("{:x}", Sha256::digest(&index)) == pin,
        "plugin index digest differs from the client"
    );
    let doc: serde_json::Value = serde_json::from_slice(&index)?;
    let packages = doc["packages"]
        .as_array()
        .context("plugin index packages")?;
    ensure!(
        doc["format"] == 1 && !packages.is_empty(),
        "invalid plugin index format"
    );
    let mut files = BTreeMap::new();
    files.insert("index.json".to_owned(), index);
    for item in packages {
        let name = item["path"].as_str().context("plugin ZIP name")?;
        ensure!(
            name.strip_suffix(".zip").is_some_and(|s| !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || b == b'-'
                    || b == b'_')),
            "invalid plugin ZIP name"
        );
        let file = dir.join(name);
        ensure!(
            file.symlink_metadata()?.is_file(),
            "missing plugin ZIP {name}"
        );
        let bytes = fs::read(file)?;
        ensure!(
            item["bytes"] == bytes.len()
                && item["sha256"] == format!("{:x}", Sha256::digest(&bytes)),
            "incorrect ZIP {name}"
        );
        ensure!(
            item["official"] == true
                && item["api"] == 2
                && ["id", "publisher", "version", "api", "requires"]
                    .iter()
                    .all(|key| item[*key] == item["manifest"][*key]),
            "plugin identity mismatch {name}"
        );
        let raw = {
            let mut zip = zip::ZipArchive::new(Cursor::new(&bytes))?;
            let mut raw = Vec::new();
            zip.by_name("plugin.json")?
                .take(manifest_limit + 1)
                .read_to_end(&mut raw)?;
            raw
        };
        ensure!(
            raw.len() as u64 <= manifest_limit
                && serde_json::from_slice::<serde_json::Value>(&raw)? == item["manifest"],
            "plugin manifest mismatch in {name}"
        );
        ensure!(
            files.insert(name.to_owned(), bytes).is_none(),
            "duplicate plugin ZIP {name}"
        );
    }
    ensure!(
        fs::read_dir(dir)?.count() == files.len(),
        "unexpected bundled plugin resources"
    );
    Ok(files)
}
