//! Startup holds the configuration directory lock. Only discard an interrupted
//! exchange when both files are still the exact pair YeZi prepared.
use super::{open_config_file, warn_user_config_io, ConfigSnapshot, FileIdentity, CONFIG_FILE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
};

pub(super) const MARKER: &str = "exchange.json";

#[derive(Serialize, Deserialize, PartialEq, Eq)]
struct Proof {
    volume: u64,
    index: u64,
    hash: String,
}

impl Proof {
    fn new(id: &FileIdentity, bytes: &[u8]) -> Self {
        Self {
            volume: id.volume,
            index: id.index,
            hash: format!("{:x}", Sha256::digest(bytes)),
        }
    }

    fn read(path: &Path) -> io::Result<Self> {
        if !fs::symlink_metadata(path)?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut file = open_config_file(path)?;
        let id = FileIdentity::read(&file)?;
        if id.links != 1 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut hash = Sha256::new();
        io::copy(&mut file, &mut hash)?;
        Ok(Self {
            volume: id.volume,
            index: id.index,
            hash: format!("{:x}", hash.finalize()),
        })
    }
}

pub(super) fn record(
    dir: &Path,
    original: &ConfigSnapshot,
    staged: &FileIdentity,
    content: &[u8],
) -> io::Result<()> {
    let pair = [
        Proof::new(&original.identity, original.content.as_bytes()),
        Proof::new(staged, content),
    ];
    let mut marker = fs::File::create_new(dir.join(MARKER))?;
    marker.write_all(&serde_json::to_vec(&pair)?)?;
    marker.sync_all()
}

fn clean(dir: &Path, live: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(());
        }
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let mut saved = None;
    let mut marked = false;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        match entry.file_name().to_str() {
            Some(MARKER) => marked = true,
            Some("candidate" | "previous") if saved.is_none() => saved = Some(entry.path()),
            _ => {
                return Err(io::Error::other(
                    "unrecognized configuration backup retained",
                ))
            }
        }
    }
    if marked {
        let marker = dir.join(MARKER);
        let [original, staged]: [Proof; 2] =
            serde_json::from_reader(open_config_file(&marker)?.take(4096))?;
        if let Some(saved) = saved {
            let current = Proof::read(live)?;
            let backup = Proof::read(&saved)?;
            if !(current == original && backup == staged || current == staged && backup == original)
            {
                return Err(io::Error::other("changed configuration backup retained"));
            }
            fs::remove_file(saved)?;
        }
        fs::remove_file(marker)?;
    }
    fs::remove_dir(dir)
}

pub(super) fn sweep(root: &Path) -> bool {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return true,
        Err(err) => {
            warn_user_config_io("recover", root, &err);
            return false;
        }
    };
    let mut ok = true;
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                warn_user_config_io("recover", root, &err);
                ok = false;
                continue;
            }
        };
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(".yezi-config-")
        {
            if let Err(err) = clean(&entry.path(), &root.join(CONFIG_FILE)) {
                warn_user_config_io("recover", &entry.path(), &err);
                ok = false;
            }
        }
    }
    ok
}
