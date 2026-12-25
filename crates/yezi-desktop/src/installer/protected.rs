//! Recoverable removal of *listed* files only. A portable directory may contain
//! unrelated state; directory ownership is not permission to remove its contents.
use super::{
    blocking_io::FileAccess,
    portable::{manifest_path, PortableManifest, DEFAULT_EXTRACT_LIMITS, YEZI_MANIFEST_FILE},
    single_file::{content_digest, observe, proof},
};
use crate::AppResult;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Component, Path, PathBuf},
};
use yezi_model::models::InstalledApp;

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Files {
    pub root: PathBuf,
    pub entries: BTreeMap<PathBuf, String>,
    /// Listed files whose bytes differ from the installation receipt. An
    /// upgrade keeps them when the new release no longer ships that path.
    #[serde(skip)]
    pub changed: BTreeSet<PathBuf>,
    /// Install-time content digests from the previous receipt, consulted only
    /// for listed files that the incoming release no longer ships.
    #[serde(skip)]
    pub recorded_digests: BTreeMap<PathBuf, String>,
}

fn failure(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn owned(
    state: &(impl FileAccess + ?Sized),
    app_id: &str,
    root: &Path,
) -> AppResult<()> {
    let all = state.file_db()?.get_managed_records()?;
    let normalize = |p: &Path| {
        let p = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        if cfg!(windows) {
            PathBuf::from(p.to_string_lossy().to_lowercase())
        } else {
            p
        }
    };
    let base = normalize(root);
    for other in all.into_iter().filter(|a| a.app_id != app_id) {
        let target = normalize(Path::new(other.install_path.trim_matches('"')));
        if target.starts_with(&base) || base.starts_with(&target) {
            return Err("另一个管理记录正在使用该位置".into());
        }
    }
    Ok(())
}

impl Files {
    pub fn new(root: PathBuf, entries: BTreeMap<PathBuf, String>) -> Self {
        Self {
            root,
            entries,
            changed: BTreeSet::new(),
            recorded_digests: BTreeMap::new(),
        }
    }

    pub fn one(path: &Path, identity: &str) -> AppResult<Self> {
        Ok(Self::new(
            path.parent().ok_or("缺少程序目录")?.to_path_buf(),
            BTreeMap::from([(
                PathBuf::from(path.file_name().ok_or("缺少文件名")?),
                identity.into(),
            )]),
        ))
    }

    pub fn capture(root: &Path, app: &InstalledApp) -> AppResult<Self> {
        let manifest = root.join(YEZI_MANIFEST_FILE);
        if !super::uninstall::is_safe_owned_dir_for_removal(root)
            || !yezi_model::path_utils::is_placement_dir_name(&app.app_id, root.file_name())
        {
            return Err("无法核实便携安装目录".into());
        }
        let manifest_proof = proof(&manifest)?;
        if fs::metadata(&manifest).map_err(failure)?.len() > 64 * 1024 * 1024 {
            return Err("清单超出限制".into());
        }
        let data: PortableManifest =
            serde_json::from_slice(&fs::read(&manifest).map_err(failure)?).map_err(failure)?;
        check_owner(&data, &app.app_id)?;
        if data.schema != 1
            || data.files.len() > DEFAULT_EXTRACT_LIMITS.max_entries
            || proof(&manifest)? != manifest_proof
        {
            return Err("便携清单已变化或无效".into());
        }
        let mut entries = BTreeMap::from([(PathBuf::from(YEZI_MANIFEST_FILE), manifest_proof)]);
        for entry in data.files {
            let rel = manifest_path(&entry);
            if rel.components().any(|c| !matches!(c, Component::Normal(_)))
                || entries.contains_key(&rel)
            {
                return Err("清单路径无效".into());
            }
            entries.insert(rel.clone(), proof(&root.join(rel))?);
        }
        let main = Path::new(&app.install_path)
            .strip_prefix(root)
            .map_err(failure)?;
        if !entries.contains_key(main) {
            return Err("安装清单中没有主程序".into());
        }
        Ok(Self::new(root.to_owned(), entries))
    }

    pub fn attest(root: &Path, app: &InstalledApp, staged: &str) -> AppResult<()> {
        if serde_json::to_string(&Self::capture(root, app)?)? != staged {
            return Err("发布后文件或清单被替换，未授予删除权限".into());
        }
        Ok(())
    }

    fn resolve_listed(
        app: &InstalledApp,
        raw: Option<&str>,
    ) -> AppResult<(Option<Self>, PathBuf, Vec<PathBuf>)> {
        let bound = raw
            .map(serde_json::from_str::<Self>)
            .transpose()
            .map_err(failure)?;
        let root = match &bound {
            Some(bound) => bound.root.clone(),
            None => receiptless_root(app)
                .ok_or("旧安装缺少文件凭据，且不在 YeZi 便携目录中，请手动处理或从列表移除")?,
        };
        if !super::uninstall::is_safe_owned_dir_for_removal(&root)
            || !yezi_model::path_utils::is_placement_dir_name(&app.app_id, root.file_name())
        {
            return Err("无法核实便携安装目录".into());
        }
        // A receipt survives a directory being moved away and its short name
        // being reused by another channel. Never fall back on an owner conflict.
        let manifest = read_manifest(&root)?;
        if let Some(data) = &manifest {
            check_owner(data, &app.app_id)?;
        }
        let listed = match (manifest, &bound) {
            (Some(data), None) if !data.identifies(&app.app_id, &root) => {
                return Err("便携清单无效".into());
            }
            (Some(data), None) => {
                let listed = listed_files(data)?;
                let main = Path::new(app.install_path.trim_matches('"'))
                    .strip_prefix(&root)
                    .map_err(|_| "安装清单中没有主程序")?;
                let has_main = listed.iter().any(|p| {
                    if cfg!(windows) {
                        p.to_string_lossy()
                            .eq_ignore_ascii_case(&main.to_string_lossy())
                    } else {
                        p == main
                    }
                });
                if !has_main {
                    return Err("安装清单中没有主程序".into());
                }
                listed
            }
            (Some(data), Some(_)) => listed_files(data)?,
            (None, Some(bound)) => bound.entries.keys().cloned().collect(),
            (None, None) => return Err("便携目录缺少 YeZi 清单".into()),
        };
        Ok((bound, root, listed))
    }

    /// Resolves the owned portable directory and its existing regular listed
    /// files without hashing every file. Every intermediate subdirectory under
    /// `root` is checked not to be a symlink or junction. Used for uninstall,
    /// directory locking, and terminal verification where per-file content
    /// diffs are not needed.
    pub fn listed(app: &InstalledApp, raw: Option<&str>) -> AppResult<Self> {
        let (_, root, listed) = Self::resolve_listed(app, raw)?;
        let mut files = Self::new(root, BTreeMap::new());
        let mut safe_dirs = std::collections::HashSet::new();
        for rel in listed {
            if !safe_subdirectories(&files.root, &rel, &mut safe_dirs)
                .map_err(|e| format!("{}：{e}", rel.display()))?
            {
                continue;
            }
            let path = files.root.join(&rel);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_file() => {}
                // Deleted or replaced by a link/directory: not ours to act on.
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}：{e}", rel.display()).into()),
            }
            #[cfg(windows)]
            if super::leftovers::is_name_surrogate_path(&path)
                .map_err(|e| format!("{}：{e}", rel.display()))?
            {
                continue;
            }
            files.entries.insert(rel, String::new());
        }
        Ok(files)
    }

    /// The files an upgrade of a YeZi portable directory acts on now, recorded
    /// with cheap metadata observations (`size:mtime:file_id`) rather than
    /// hashing the whole tree. Content digests are only computed later for
    /// listed files dropped by the incoming release (see [`mark_dropped_changes`]).
    pub fn current(app: &InstalledApp, raw: Option<&str>) -> AppResult<Self> {
        let (bound, root, listed) = Self::resolve_listed(app, raw)?;
        let mut files = Self::new(root, BTreeMap::new());
        for rel in listed {
            let path = files.root.join(&rel);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.is_file() => {}
                // Deleted or replaced by a link/directory: not ours to act on.
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}：{e}", rel.display()).into()),
            }
            let obs = observe(&path).map_err(|e| format!("{}：{e}", rel.display()))?;
            if let Some(digest) = bound
                .as_ref()
                .and_then(|b| b.entries.get(&rel))
                .and_then(|old| content_digest(old))
            {
                files.recorded_digests.insert(rel.clone(), digest);
            }
            files.entries.insert(rel, obs);
        }
        Ok(files)
    }

    /// Checks only listed files absent from `promote` (dropped by the incoming
    /// release) to detect user modifications that must be preserved.
    pub fn mark_dropped_changes(&mut self, promote: &Path) -> Result<(), String> {
        for (rel, recorded_digest) in &self.recorded_digests {
            if !self.entries.contains_key(rel) {
                continue;
            }
            if !matches!(promote.join(rel).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                continue;
            }
            let now = proof(&self.root.join(rel)).map_err(|e| format!("{}：{e}", rel.display()))?;
            if content_digest(&now).as_deref() != Some(recorded_digest.as_str()) {
                self.changed.insert(rel.clone());
            }
        }
        Ok(())
    }

    /// Deletes the listed files that are still regular files (under non-link
    /// subdirectories), then the directories this leaves empty. Unlisted
    /// content stays where it is. The root itself goes only for a YeZi portable
    /// directory (it carries the manifest); a single file's containing
    /// directory is never removed.
    pub fn remove(&self) -> AppResult<()> {
        let mut dirs = BTreeSet::new();
        let mut safe_dirs = std::collections::HashSet::new();
        for (rel, expected) in &self.entries {
            if !safe_subdirectories(&self.root, rel, &mut safe_dirs)
                .map_err(|e| format!("{}：{e}", rel.display()))?
            {
                continue;
            }
            let path = self.root.join(rel);
            match fs::symlink_metadata(&path) {
                Ok(meta) if meta.file_type().is_file() => {}
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{}：{e}", rel.display()).into()),
            }
            #[cfg(windows)]
            if super::leftovers::is_name_surrogate_path(&path)
                .map_err(|e| format!("{}：{e}", rel.display()))?
            {
                continue;
            }
            if !expected.is_empty() && proof(&path)? != *expected {
                return Err("程序身份已变化，请重新核对或选择「从列表移除」".into());
            }
            remove_file(&path).map_err(|e| {
                format!(
                    "无法删除 {}：{e}。如果应用仍在运行，请退出后重试",
                    rel.display()
                )
            })?;
            dirs.extend(
                rel.ancestors()
                    .skip(1)
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(Path::to_path_buf),
            );
        }
        let mut dirs: Vec<_> = dirs.into_iter().collect();
        dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for dir in dirs {
            // Fails harmlessly when user content remains.
            let _ = fs::remove_dir(self.root.join(dir));
        }
        if self.entries.contains_key(Path::new(YEZI_MANIFEST_FILE)) {
            let _ = fs::remove_dir(&self.root);
        }
        Ok(())
    }

    pub fn move_to(&self, backup: &Path) -> AppResult<()> {
        let mut moved = Vec::new();
        let result: AppResult<()> = (|| {
            for (rel, expected) in &self.entries {
                let src = self.root.join(rel);
                let dst = backup.join(rel);
                fs::create_dir_all(dst.parent().ok_or("无恢复目录")?).map_err(failure)?;
                relocate(&src, &dst, expected)?;
                moved.push((src, dst, expected));
            }
            Ok(())
        })();
        if let Err(error) = result {
            for (src, dst, expected) in moved.into_iter().rev() {
                if relocate(&dst, &src, expected).is_err() {
                    return Err(
                        format!("移动未完成，恢复材料位于 {}：{error}", backup.display()).into(),
                    );
                }
            }
            return Err(error);
        }
        Ok(())
    }
}

/// Checks whether `dir` itself is a real directory (not a symlink or Windows
/// directory junction), without rejecting junction ancestors above it.
/// Returns `Ok(None)` if `dir` does not exist, `Ok(Some(true))` if it is a
/// real non-link directory, and `Ok(Some(false))` if it is a link or non-dir.
pub(super) fn check_real_dir_not_link(dir: &Path) -> io::Result<Option<bool>> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    #[cfg(windows)]
    let is_link = super::leftovers::is_name_surrogate_path(dir)?;
    #[cfg(not(windows))]
    let is_link = meta.file_type().is_symlink();
    Ok(Some(!is_link && meta.file_type().is_dir()))
}

/// Verifies that every intermediate directory along `rel` inside `root` is a
/// real directory (never a symlink or Windows directory junction), caching
/// already-verified subdirectories across the manifest traversal.
pub(super) fn safe_subdirectories(
    root: &Path,
    rel: &Path,
    verified: &mut std::collections::HashSet<PathBuf>,
) -> io::Result<bool> {
    let Some(parent) = rel.parent() else {
        return Ok(true);
    };
    let mut cur = PathBuf::new();
    for component in parent.components() {
        let Component::Normal(part) = component else {
            return Ok(false);
        };
        cur.push(part);
        if verified.contains(&cur) {
            continue;
        }
        let full = root.join(&cur);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        }
        #[cfg(windows)]
        if super::leftovers::is_name_surrogate_path(&full)? {
            return Ok(false);
        }
        verified.insert(cur.clone());
    }
    Ok(true)
}

/// A manifest for the same application, or a legacy manifest under its full ID hash.
pub(super) fn receiptless_root(app: &InstalledApp) -> Option<PathBuf> {
    let names = yezi_model::path_utils::placement_dir_names(&app.app_id);
    Path::new(app.install_path.trim_matches('"'))
        .ancestors()
        .skip(1)
        .find(|dir| {
            names
                .iter()
                .any(|name| dir.file_name() == Some(std::ffi::OsStr::new(name)))
                && yezi_scanner::paths::portable_manifest(dir)
                    .is_some_and(|m| m.identifies(&app.app_id, dir))
        })
        .map(Path::to_path_buf)
}

fn check_owner(data: &PortableManifest, app_id: &str) -> Result<(), String> {
    if data.app_id.as_deref().is_some_and(|owner| {
        yezi_model::canonical_lookup_id(owner) != yezi_model::canonical_lookup_id(app_id)
    }) {
        return Err("便携目录已属于其他应用，请核对安装位置或从列表移除旧记录".into());
    }
    Ok(())
}

/// A program can live below bin/ or another subdirectory. A conflicting
/// manifest invalidates the recorded path even if the executable still exists.
pub(super) fn check_entry_owner(app: &InstalledApp) -> Result<(), String> {
    let entry = Path::new(yezi_scanner::version::unquote_path(&app.install_path));
    let names = yezi_model::path_utils::placement_dir_names(&app.app_id);
    for root in entry.ancestors() {
        if root
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| names.iter().any(|n| n.eq_ignore_ascii_case(name)))
            && root.is_dir()
        {
            check_directory_owner(root, &app.app_id)?;
        }
    }
    Ok(())
}

pub(super) fn check_directory_owner(root: &Path, id: &str) -> Result<(), String> {
    if let Some(data) = read_manifest(root)? {
        check_owner(&data, id)?;
    }
    Ok(())
}

fn read_manifest(root: &Path) -> Result<Option<PortableManifest>, String> {
    let manifest = root.join(YEZI_MANIFEST_FILE);
    let meta = match fs::symlink_metadata(&manifest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(failure)?,
    };
    if !meta.is_file() || meta.len() > 64 * 1024 * 1024 {
        return Err("便携清单无效".into());
    }
    // A torn write carries no usable file list. Only a bound installation
    // can fall back to its receipt. Valid manifests still require owner checks.
    match serde_json::from_slice(&fs::read(&manifest).map_err(failure)?) {
        Ok(data) => Ok(Some(data)),
        Err(err) if err.is_eof() || err.is_syntax() => Ok(None),
        Err(err) => Err(failure(err)),
    }
}

/// The manifest and every path it lists, relative to the installation root.
fn listed_files(data: PortableManifest) -> AppResult<Vec<PathBuf>> {
    if data.schema != 1 {
        return Err("便携清单无效".into());
    }
    let mut listed = BTreeSet::from([PathBuf::from(YEZI_MANIFEST_FILE)]);
    for entry in data.files {
        let rel = manifest_path(&entry);
        if rel.as_os_str().is_empty()
            || rel.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err("清单路径无效".into());
        }
        listed.insert(rel);
    }
    Ok(listed.into_iter().collect())
}

/// Returns the enclosing `.yezi-…` upgrade slot directory for `backup`, if any.
pub(super) fn previous_slot(backup: &Path) -> Option<&Path> {
    if backup
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return None;
    }
    let name = backup.file_name()?;
    if name.is_empty()
        || !matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
    {
        return None;
    }
    backup.parent().filter(|slot| {
        slot.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with(".yezi-"))
    })
}

/// Recursively deletes a real directory tree without following symlinks or
/// junctions, clearing read-only attributes on Windows before removal.
pub(super) fn remove_dir_tree(dir: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(dir)?;
    #[cfg(windows)]
    let is_link = super::leftovers::is_name_surrogate_path(dir)?;
    #[cfg(not(windows))]
    let is_link = meta.file_type().is_symlink();
    if is_link || !meta.file_type().is_dir() {
        return Err(io::Error::other("拒绝递归删除非普通目录或符号链接"));
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let child = entry.path();
        let child_meta = fs::symlink_metadata(&child)?;
        #[cfg(windows)]
        let child_link = super::leftovers::is_name_surrogate_path(&child)?;
        #[cfg(not(windows))]
        let child_link = child_meta.file_type().is_symlink();
        if child_link {
            // Remove the link itself, never its target.
            if child_meta.file_type().is_dir() || cfg!(windows) && fs::remove_dir(&child).is_ok() {
                let _ = fs::remove_dir(&child);
            } else {
                remove_file(&child)?;
            }
        } else if child_meta.file_type().is_dir() {
            remove_dir_tree(&child)?;
        } else {
            remove_file(&child)?;
        }
    }
    #[cfg(windows)]
    if meta.permissions().readonly() {
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(dir, perms);
    }
    fs::remove_dir(dir)
}

/// Deletes a file or a whole directory tree without following links in it.
pub(super) fn remove_tree(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let is_link = super::leftovers::is_name_surrogate_path(path)?;
    #[cfg(not(windows))]
    let is_link = meta.file_type().is_symlink();
    if !is_link && meta.file_type().is_dir() {
        remove_dir_tree(path)
    } else if is_link && cfg!(windows) {
        fs::remove_dir(path).or_else(|_| remove_file(path))
    } else {
        remove_file(path)
    }
}

/// Deletes an upgrade's parked previous version once the new version is
/// recorded, together with its `.yezi-…` slot. Nothing outside such a slot
/// is accepted.
pub(super) fn discard_previous(backup: &Path) -> io::Result<()> {
    let slot = previous_slot(backup).ok_or_else(|| io::Error::other("不是 YeZi 升级备份位置"))?;
    match check_real_dir_not_link(slot)? {
        None => return Ok(()),
        Some(false) => return Err(io::Error::other("拒绝删除非普通目录或符号链接")),
        Some(true) => {}
    }
    match remove_tree(backup) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    match fs::remove_dir(slot) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// `remove_file`, clearing a read-only attribute that would block it on Windows.
pub(super) fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && cfg!(windows) => {
            let mut perms = fs::symlink_metadata(path)?.permissions();
            if !perms.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)]
            perms.set_readonly(false);
            fs::set_permissions(path, perms)?;
            fs::remove_file(path)
        }
        other => other,
    }
}

pub(super) fn download_stage() -> std::io::Result<tempfile::TempDir> {
    let root = std::env::temp_dir();
    #[cfg(windows)]
    let root = expand_temp_alias(root)?;
    private_builder().prefix("yezi-install-").tempdir_in(root)
}

// Windows can supply an 8.3 alias in TEMP. Expand only the system temp root
// before creating the stage. Keep reparse points visible to the staged-file checks.
#[cfg(windows)]
fn expand_temp_alias(root: PathBuf) -> std::io::Result<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;

    if !root.as_os_str().as_encoded_bytes().contains(&b'~') {
        return Ok(root);
    }
    let short: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    let mut long = vec![0u16; 32768];
    // SAFETY: the input is NUL-terminated and the output size is in UTF-16 units.
    let len = unsafe { GetLongPathNameW(short.as_ptr(), long.as_mut_ptr(), long.len() as u32) };
    if len == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if len as usize >= long.len() {
        return Err(std::io::Error::other("临时目录路径过长"));
    }
    Ok(std::ffi::OsString::from_wide(&long[..len as usize]).into())
}

pub(super) fn private_builder() -> tempfile::Builder<'static, 'static> {
    let builder = tempfile::Builder::new();
    #[cfg(unix)]
    let builder = {
        use std::os::unix::fs::PermissionsExt;
        let mut builder = builder;
        builder.permissions(fs::Permissions::from_mode(0o700));
        builder
    };
    builder
}

/// Unix 创建时请求 0700 权限。Windows 继承父目录的 ACL，需要私有权限的调用方须另行验证。
pub(super) fn create_installer_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}

/// Same-volume no-clobber only. Never fall back to copy + delete.
pub(super) fn relocate(src: &Path, dst: &Path, expected: &str) -> AppResult<()> {
    if proof(src)? != expected {
        return Err("程序已变化".into());
    }
    #[cfg(windows)]
    super::leftovers::quarantine_file(src, dst, expected).map_err(failure)?;
    #[cfg(unix)]
    {
        use rustix::fs::{openat, renameat_with, Mode, OFlags, RenameFlags, CWD};
        fn parent(path: &Path) -> AppResult<fs::File> {
            let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC;
            let mut fd = openat(CWD, "/", flags, Mode::empty()).map_err(failure)?;
            for c in path.parent().ok_or("无父目录")?.components() {
                match c {
                    Component::RootDir => (),
                    Component::Normal(n) => {
                        fd = openat(&fd, n, flags, Mode::empty()).map_err(failure)?
                    }
                    _ => return Err("目录含非规范路径".into()),
                }
            }
            Ok(fd.into())
        }
        let old = parent(src)?;
        let new = parent(dst)?;
        let a = src.file_name().ok_or("无文件名")?;
        let b = dst.file_name().ok_or("无文件名")?;
        if proof(src)? != expected {
            return Err("程序已变化".into());
        }
        renameat_with(&old, a, &new, b, RenameFlags::NOREPLACE).map_err(failure)?;
        if proof(dst).as_deref() != Ok(expected) {
            let _ = renameat_with(&new, b, &old, a, RenameFlags::NOREPLACE);
            return Err("隔离时对象变化，需核对恢复目录".into());
        }
        old.sync_all()
            .and_then(|_| new.sync_all())
            .map_err(failure)?;
    }
    if proof(dst)? != expected || src.try_exists().map_err(failure)? {
        return Err("未确认文件移入恢复目录".into());
    }
    Ok(())
}
