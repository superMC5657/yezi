//! Desktop plugin service. Only the content provider can supply text.
mod bundle;
mod contract;
mod host;
mod market;
mod package;
mod runtime;
mod service;
pub use contract::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
pub use service::Plugins;
use std::{
    collections::{BTreeMap as Map, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use yezi_model::sha256_digest_hex as digest;
fn nonce() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn encode(v: &impl Serialize) -> Vec<u8> {
    serde_json::to_vec(v).expect("serializable plugin DTO")
}
fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = path.parent().ok_or(Error::Io)?;
    fs::create_dir_all(dir)?;
    // tempfile uses Win32 rename directly and needs an extended-length destination.
    #[cfg(windows)]
    let absolute = fs::canonicalize(dir)?;
    #[cfg(windows)]
    let dir = absolute.as_path();
    #[cfg(windows)]
    let path = dir.join(path.file_name().ok_or(Error::Io)?);
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path).map_err(|_| Error::Io)?;
    Ok(())
}

#[cfg(test)]
mod tests;
