use std::fs::{self, DirEntry};
use std::io;
use std::path::Path;

pub(crate) const DIR_LIMIT: usize = 2000;

/// Bound enumeration itself (including unreadable entries), not just the returned candidates.
pub(crate) fn read_dir(
    path: impl AsRef<Path>,
) -> io::Result<impl Iterator<Item = io::Result<DirEntry>>> {
    let path = path.as_ref().to_path_buf();
    Ok(fs::read_dir(&path)?
        .enumerate()
        .map_while(move |(i, entry)| {
            if i >= DIR_LIMIT {
                log::debug!(
                    "Truncated scanner directory {} after {DIR_LIMIT} entries",
                    path.display()
                );
                None
            } else {
                Some(entry)
            }
        })
        .fuse())
}

pub(crate) fn plain_metadata(path: &Path) -> Option<fs::Metadata> {
    let meta = path.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() {
        return None;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return None;
        } // FILE_ATTRIBUTE_REPARSE_POINT
    }
    Some(meta)
}

pub(crate) fn plain_dir(path: &Path) -> bool {
    plain_metadata(path).is_some_and(|m| m.is_dir())
}

pub(crate) fn plain_file(path: &Path) -> bool {
    plain_metadata(path).is_some_and(|m| m.is_file())
}

/// A configured relative path must stay inside this directory and must not cross a link.
pub(crate) fn plain_child(base: &Path, rel: &Path) -> Option<std::path::PathBuf> {
    let mut path = base.to_owned();
    for part in rel.components() {
        match part {
            std::path::Component::Normal(name) => {
                path.push(name);
                plain_metadata(&path)?;
            }
            std::path::Component::CurDir => (),
            _ => return None,
        }
    }
    Some(path)
}
