//! The reviewed object is the source of the rename. No shell delete or
//! cross-volume copy/delete fallback. Destination replacement is always off.
use super::policy;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read},
    os::windows::{
        fs::{FileTimesExt, MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::*;

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_NODES: usize = 64;
const ACCESS: u32 = 0x1 | 0x80 | 0x20000; // READ_DATA / LIST_DIRECTORY, READ_ATTRIBUTES, READ_CONTROL
pub(super) const REMOVE: u32 = 0x10000;
pub(super) const FLAGS: u32 = FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT;
fn unsafe_path() -> io::Error {
    io::Error::other("路径不安全、不可访问或文件身份已变化")
}

pub(super) fn validate(path: &Path) -> io::Result<()> {
    let s = path
        .to_str()
        .filter(|s| policy::local_path(s))
        .ok_or_else(unsafe_path)?;
    let root: Vec<_> = s[..3].encode_utf16().chain([0]).collect();
    // SAFETY: NUL-terminated, local drive root.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        return Err(unsafe_path());
    }
    Ok(())
}
fn matches_path(file: &File, path: &Path) -> io::Result<()> {
    let mut buf = vec![0u16; 32768];
    // SAFETY: live file, writable UTF-16 buffer, length in code units.
    let n = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    if n == 0 || n >= buf.len() {
        return Err(unsafe_path());
    }
    let actual = String::from_utf16(&buf[..n]).map_err(|_| unsafe_path())?;
    if actual
        .strip_prefix(r"\\?\")
        .is_none_or(|s| !s.eq_ignore_ascii_case(path.to_str().unwrap_or_default()))
    {
        return Err(unsafe_path());
    }
    Ok(())
}
pub(super) fn identity(file: &File) -> io::Result<[u64; 4]> {
    let meta = file.metadata()?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(unsafe_path());
    }
    // SAFETY: the file outlives the call; the structure has no invalid bit patterns.
    let info = unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        info
    };
    if (meta.is_file() && info.nNumberOfLinks != 1)
        || (info.nFileIndexLow == 0 && info.nFileIndexHigh == 0)
    {
        return Err(unsafe_path());
    }
    Ok([
        info.dwVolumeSerialNumber as u64,
        info.nFileIndexHigh as u64,
        info.nFileIndexLow as u64,
        meta.creation_time(),
    ])
}

// Reject named data streams even when the submitted path uses no colon.
// A fixed buffer suffices for the single permitted unnamed stream. Any
// overflow or unavailable stream inventory is a refusal, not an empty list.
fn no_extra_streams(file: &File, directory: bool) -> io::Result<()> {
    let mut buf = [0u64; 64];
    // SAFETY: the aligned buffer is large enough for FILE_STREAM_INFO and
    // the only accepted stream name. Check its exact byte count before use.
    unsafe {
        let ptr = buf.as_mut_ptr().cast::<FILE_STREAM_INFO>();
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            ptr.cast(),
            std::mem::size_of_val(&buf) as u32,
        ) == 0
        {
            let error = io::Error::last_os_error();
            if directory && error.raw_os_error() == Some(38) {
                return Ok(());
            } // ERROR_HANDLE_EOF
            return Err(error);
        }
        let default: Vec<_> = "::$DATA".encode_utf16().collect();
        if (*ptr).NextEntryOffset != 0
            || (*ptr).StreamNameLength as usize != default.len() * 2
            || std::slice::from_raw_parts(
                std::ptr::addr_of!((*ptr).StreamName).cast::<u16>(),
                default.len(),
            ) != default
        {
            return Err(unsafe_path());
        }
    }
    Ok(())
}

pub(super) fn verify(file: &File, path: &Path, is_dir: bool) -> io::Result<()> {
    identity(file)?;
    if file.metadata()?.is_dir() != is_dir {
        return Err(unsafe_path());
    }
    if !is_dir {
        no_extra_streams(file, false)?;
    }
    matches_path(file, path)
}
pub(super) fn open(path: &Path, is_dir: bool, access: u32, share: u32) -> io::Result<File> {
    let f = File::options()
        .access_mode(ACCESS | access)
        .share_mode(share)
        .custom_flags(FLAGS)
        .open(path)?;
    verify(&f, path, is_dir)?;
    Ok(f)
}
pub(in crate::installer) fn pin_path(path: &Path, create: bool) -> io::Result<Vec<File>> {
    validate(path)?;
    let mut pins = vec![];
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if create && !p.try_exists()? {
            fs::create_dir(p)?;
        }
        // LIST_DIRECTORY participates in share checks; attributes alone do not.
        pins.push(open(p, true, 0, FILE_SHARE_READ | FILE_SHARE_WRITE)?);
    }
    Ok(pins)
}
fn parents(path: &Path) -> io::Result<Vec<File>> {
    validate(path)?;
    pin_path(path.parent().ok_or_else(unsafe_path)?, false)
}
fn digest(mut file: &File, remaining: &mut u64) -> io::Result<String> {
    use std::io::Seek;
    let meta = file.metadata()?;
    let id = identity(file)?;
    *remaining = remaining
        .checked_sub(meta.len())
        .ok_or_else(|| io::Error::other("超出校验大小限制"))?;
    file.rewind()?;
    let mut hash = Sha256::new();
    if io::copy(&mut file.take(meta.len() + 1), &mut hash)? != meta.len()
        || file.metadata()?.last_write_time() != meta.last_write_time()
        || id != identity(file)?
    {
        return Err(unsafe_path());
    }
    Ok(serde_json::to_string(&(
        (
            id,
            meta.len(),
            meta.last_write_time(),
            meta.file_attributes(),
        ),
        hex::encode(hash.finalize()),
    ))?)
}

/// Keep the exact downloaded bytes and all path components stable across a
/// possibly delayed Windows consent dialog, without applying leftover scan limits.
pub(in crate::installer) fn pin_downloaded(path: &Path, sha: &str) -> io::Result<Vec<File>> {
    let mut pins = parents(path)?;
    let mut file = open(path, false, 0, FILE_SHARE_READ)?;
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha) {
        return Err(unsafe_path());
    }
    pins.push(file);
    Ok(pins)
}

pub(in crate::installer) fn pin_program(path: &Path, expected: &str) -> io::Result<Vec<File>> {
    let mut pins = parents(path)?;
    let handle = open(path, false, 0, FILE_SHARE_READ)?;
    let mut remaining = MAX_BYTES;
    if digest(&handle, &mut remaining)? != expected {
        return Err(unsafe_path());
    }
    pins.push(handle);
    Ok(pins)
}

pub(in crate::installer) fn file_proof(path: &Path) -> io::Result<String> {
    let _pins = parents(path)?;
    let mut remaining = MAX_BYTES;
    digest(&open(path, false, 0, FILE_SHARE_READ)?, &mut remaining)
}

fn rename(file: &File, dest: &Path) -> io::Result<()> {
    validate(dest)?;
    let name: Vec<_> = dest
        .to_str()
        .ok_or_else(unsafe_path)?
        .encode_utf16()
        .collect();
    if name.len() > 32767 {
        return Err(unsafe_path());
    }
    let bytes = std::mem::size_of_val(&name[..]);
    let len = std::mem::size_of::<FILE_RENAME_INFO>() + bytes;
    let mut buf = vec![0u64; len.div_ceil(8)];
    // SAFETY: zeroed, aligned FILE_RENAME_INFO with space for the filename;
    // the zero union disables replacement, and the handle owns DELETE access.
    unsafe {
        let ptr = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        (*ptr).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            std::ptr::addr_of_mut!((*ptr).FileName).cast(),
            name.len(),
        );
        if SetFileInformationByHandle(file.as_raw_handle(), FileRenameInfo, ptr.cast(), len as u32)
            == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

// NTFS can inherit the previous occupant's creation time when a name is
// reused. Ordinary moves must also work without FILE_WRITE_ATTRIBUTES.
fn preserve_created(file: &File, created: std::time::SystemTime) -> io::Result<()> {
    if file.metadata()?.created()? == created {
        return Ok(());
    }
    // SAFETY: reopen the pinned object without resolving its path again.
    // File takes ownership of the new handle only on success.
    let writer = unsafe {
        let handle = ReOpenFile(
            file.as_raw_handle(),
            FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            0,
        );
        if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        File::from_raw_handle(handle)
    };
    writer.set_times(fs::FileTimes::new().set_created(created))
}

pub(in crate::installer) fn quarantine_file(
    path: &Path,
    dest: &Path,
    expected: &str,
) -> io::Result<()> {
    let _origin = parents(path)?;
    let _backup = parents(dest)?;
    let f = open(path, false, REMOVE, FILE_SHARE_READ)?;
    let created = f.metadata()?.created()?;
    let mut remaining = MAX_BYTES;
    if digest(&f, &mut remaining)? != expected {
        return Err(unsafe_path());
    }
    rename(&f, dest)?;
    let mut budget = MAX_BYTES;
    if preserve_created(&f, created).is_err()
        || verify(&f, dest, false).is_err()
        || digest(&f, &mut budget).as_deref().ok() != Some(expected)
    {
        let _ = rename(&f, path).and_then(|()| preserve_created(&f, created));
        return Err(io::Error::other("隔离结果待核对，请检查已登记的恢复路径"));
    }
    Ok(())
}

// Only a flat, installation-attested product directory is eligible. We never
// traverse nested directories, follow links, or ignore an unreadable entry.
fn snapshot(dir: &File, path: &Path, exclude: Option<&Path>) -> io::Result<([u8; 32], u64)> {
    verify(dir, path, true)?;
    no_extra_streams(dir, true)?;
    let mut names = vec![];
    for entry in fs::read_dir(path)? {
        if names.len() >= MAX_NODES {
            return Err(io::Error::other("目录条目超限"));
        }
        names.push(entry?.file_name());
    }
    names.sort();
    let mut budget = MAX_BYTES;
    let mut hash = Sha256::new();
    hash.update(serde_json::to_vec(&identity(dir)?)?);
    for name in names {
        let p = path.join(&name);
        if exclude == Some(p.as_path()) {
            continue;
        }
        let s = name
            .to_str()
            .filter(|s| policy::owned_child(s))
            .ok_or_else(|| io::Error::other("存在其他程序、子目录或未归属数据"))?;
        let child = open(&p, false, 0, FILE_SHARE_READ)?;
        hash.update(serde_json::to_vec(&(s, digest(&child, &mut budget)?))?);
    }
    Ok((hash.finalize().into(), MAX_BYTES - budget))
}
pub(super) fn directory(path: &Path, exclude: Option<&Path>) -> io::Result<([u8; 32], u64)> {
    let _origin = parents(path)?;
    let f = open(path, true, 0, FILE_SHARE_READ)?;
    snapshot(&f, path, exclude)
}
pub(super) fn quarantine_dir(path: &Path, dest: &Path, expected: &[u8; 32]) -> io::Result<()> {
    let _origin = parents(path)?;
    let _backup = parents(dest)?;
    let f = open(path, true, REMOVE, FILE_SHARE_READ)?;
    if snapshot(&f, path, None)?.0 != *expected {
        return Err(unsafe_path());
    }
    rename(&f, dest)?;
    if !matches!(snapshot(&f,dest,None),Ok((hash,_)) if hash==*expected) {
        if rename(&f, path).is_err() {
            return Err(io::Error::other(
                "隔离内容已变化，原位置不可用；请核对隔离副本",
            ));
        }
        return Err(unsafe_path());
    }
    Ok(())
}

// Require explicit allow ACEs for only the current user, SYSTEM, and local
// administrators. Unknown ACE layouts and inherited grants to other users
// are not evidence of privacy. No ACL is changed to make a check pass.
pub(in crate::installer) fn private(file: &File) -> io::Result<()> {
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, LocalFree},
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            *,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let denied = || io::Error::other("备份位置权限过宽或不可验证");
    // SAFETY: all pointers are outputs of the OS. The descriptor holds its
    // owner and DACL, and the token information buffer owns its embedded SID.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(denied());
        }
        let mut user = [0u64; 128];
        let mut n = 0;
        let ok = GetTokenInformation(
            token,
            TokenUser,
            user.as_mut_ptr().cast(),
            std::mem::size_of_val(&user) as u32,
            &mut n,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(denied());
        }
        let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut descriptor = null_mut();
        let mut owner = null_mut();
        let mut acl = null_mut();
        if GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        ) != 0
        {
            return Err(denied());
        }
        let ok = (|| {
            if owner.is_null() || acl.is_null() || EqualSid(owner, sid) == 0 || IsValidAcl(acl) == 0
            {
                return false;
            }
            for i in 0..(*acl).AceCount {
                let mut entry = null_mut();
                if GetAce(acl, i.into(), &mut entry) == 0 {
                    return false;
                }
                let header = &*entry.cast::<ACE_HEADER>();
                match header.AceType {
                    1 => continue, // ACCESS_DENIED_ACE_TYPE
                    0 if header.AceSize as usize >= std::mem::size_of::<ACCESS_ALLOWED_ACE>() => {
                        let allowed =
                            std::ptr::addr_of_mut!((*entry.cast::<ACCESS_ALLOWED_ACE>()).SidStart)
                                .cast();
                        if EqualSid(sid, allowed) == 0
                            && IsWellKnownSid(allowed, WinLocalSystemSid) == 0
                            && IsWellKnownSid(allowed, WinBuiltinAdministratorsSid) == 0
                        {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            true
        })();
        LocalFree(descriptor);
        if !ok {
            return Err(denied());
        }
    }
    Ok(())
}

// base = <channel data directory>/backups/{registry,quarantine}.
pub(super) fn private_dir(base: &Path, create: bool) -> io::Result<Vec<File>> {
    let backups = base.parent().ok_or_else(unsafe_path)?;
    let data = backups.parent().ok_or_else(unsafe_path)?;
    let mut pins = pin_path(data, false)?;
    private(pins.last().ok_or_else(unsafe_path)?)?;
    for path in [backups, base] {
        if create && !path.try_exists()? {
            fs::create_dir(path)?;
        }
        let f = open(path, true, 0, FILE_SHARE_READ | FILE_SHARE_WRITE)?;
        private(&f)?;
        pins.push(f);
    }
    Ok(pins)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn deny_write_attributes(path: &Path) {
        use windows_sys::Win32::{
            Foundation::LocalFree,
            Security::{
                Authorization::{
                    ConvertStringSecurityDescriptorToSecurityDescriptorA, SDDL_REVISION_1,
                },
                SetKernelObjectSecurity, DACL_SECURITY_INFORMATION,
            },
        };
        let file = File::options().access_mode(WRITE_DAC).open(path).unwrap();
        // Deny FILE_WRITE_ATTRIBUTES (0x100) even to the owner of this fixture.
        let acl = c"D:P(D;;0x100;;;WD)(A;;FA;;;OW)(A;;FA;;;BA)(A;;FA;;;SY)";
        let mut descriptor = std::ptr::null_mut();
        // SAFETY: the descriptor is allocated by Windows, applied only to
        // the open fixture, and released after SetKernelObjectSecurity returns.
        unsafe {
            assert_ne!(
                ConvertStringSecurityDescriptorToSecurityDescriptorA(
                    acl.as_ptr().cast(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    std::ptr::null_mut(),
                ),
                0
            );
            let applied = SetKernelObjectSecurity(
                file.as_raw_handle(),
                DACL_SECURITY_INFORMATION,
                descriptor,
            );
            LocalFree(descriptor);
            assert_ne!(applied, 0);
        }
    }

    #[test]
    fn quarantine_and_restore_do_not_require_write_attributes_for_unchanged_times() {
        let dir = yezi_net::test_support::private_tempdir();
        let live = dir.path().join("tool.exe");
        let backup = dir.path().join("backup");
        fs::write(&live, b"program").unwrap();
        deny_write_attributes(&live);
        // Test the fixture's ACL without the backup semantics used for directory handles.
        // Privileged Windows runners can otherwise override the denial.
        assert_eq!(
            File::options()
                .access_mode(ACCESS | REMOVE | FILE_WRITE_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&live)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        let proof = file_proof(&live).unwrap();
        {
            let pinned = open(&live, false, REMOVE, FILE_SHARE_READ).unwrap();
            assert_eq!(
                preserve_created(&pinned, std::time::UNIX_EPOCH)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::PermissionDenied
            );
        }
        quarantine_file(&live, &backup, &proof).unwrap();
        assert_eq!(file_proof(&backup).unwrap(), proof);
        quarantine_file(&backup, &live, &proof).unwrap();
        assert_eq!(file_proof(&live).unwrap(), proof);
    }

    #[test]
    fn replacing_a_vacated_name_preserves_both_file_proofs() {
        let dir = yezi_net::test_support::private_tempdir();
        let live = dir.path().join("tool.exe");
        let backup = dir.path().join("backup");
        let staged = dir.path().join("staged");
        fs::write(&live, b"old").unwrap();
        fs::write(&staged, b"new").unwrap();
        File::options()
            .write(true)
            .open(&live)
            .unwrap()
            .set_times(fs::FileTimes::new().set_created(std::time::UNIX_EPOCH))
            .unwrap();
        let old = file_proof(&live).unwrap();
        let new = file_proof(&staged).unwrap();
        quarantine_file(&live, &backup, &old).unwrap();
        quarantine_file(&staged, &live, &new).unwrap();
        assert_eq!(file_proof(&live).unwrap(), new);
        assert_eq!(file_proof(&backup).unwrap(), old);
        quarantine_file(&live, &staged, &new).unwrap();
        quarantine_file(&backup, &live, &old).unwrap();
        assert_eq!(file_proof(&live).unwrap(), old);
    }

    #[test]
    fn handles_resist_ancestor_and_leaf_rename_and_never_replace_a_destination() {
        let dir = yezi_net::test_support::private_tempdir();
        let parent = dir.path().join("bin");
        fs::create_dir(&parent).unwrap();
        let path = parent.join("fixture.exe");
        fs::write(&path, b"a").unwrap();
        let proof = file_proof(&path).unwrap();
        let dest = dir.path().join("saved");
        {
            let _pins = parents(&path).unwrap();
            let _target = open(&path, false, REMOVE, FILE_SHARE_READ).unwrap();
            assert!(fs::rename(&parent, dir.path().join("alias")).is_err());
            assert!(fs::rename(&path, &dest).is_err());
        }
        fs::write(&dest, b"other").unwrap();
        assert!(quarantine_file(&path, &dest, &proof).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"other");
        let backup = dir.path().join("backup");
        quarantine_file(&path, &backup, &proof).unwrap();
        fs::write(&path, b"a").unwrap();
        assert!(quarantine_file(&path, &parent.join("again"), &proof).is_err());
        assert!(quarantine_file(&backup, &path, &proof).is_err());
        assert!(path.exists() && backup.exists());
    }
    #[test]
    fn tree_quarantine_requires_unchanged_installation_evidence() {
        let dir = yezi_net::test_support::private_tempdir();
        let tree = dir.path().join("fixture");
        fs::create_dir(&tree).unwrap();
        let doc = tree.join("LICENSE");
        fs::write(&doc, "fixture").unwrap();
        let (hash, _) = directory(&tree, None).unwrap();
        let other = tree.join("other.cmd");
        fs::write(&other, b"").unwrap();
        let dest = dir.path().join("backup");
        assert!(quarantine_dir(&tree, &dest, &hash).is_err());
        fs::remove_file(other).unwrap();
        let link = dir.path().join("hardlink");
        fs::hard_link(&doc, &link).unwrap();
        assert!(directory(&tree, None).is_err());
        fs::remove_file(link).unwrap();
        quarantine_dir(&tree, &dest, &hash).unwrap();
        assert_eq!(fs::read(dest.join("LICENSE")).unwrap(), b"fixture");
    }
}
