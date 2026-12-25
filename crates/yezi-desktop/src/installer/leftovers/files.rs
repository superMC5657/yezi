//! Validates reviewed files and directories before deletion or legacy recovery.
//! Only the object itself must not be a link: ancestors may be OneDrive or
//! junction folders, the volume may be removable or mapped, and benign
//! metadata streams such as `Zone.Identifier` are accepted.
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

/// Directory snapshots are bounded by node count; their byte budget only
/// guards against pathological trees. Single files are hashed in a stream.
const MAX_DIR_BYTES: u64 = 16 * 1024 * 1024 * 1024;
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
    // SAFETY: NUL-terminated drive root. Fixed, removable, mapped and RAM
    // disks are all ordinary install locations; only a missing root is not.
    if matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 0 | 1) {
        return Err(unsafe_path());
    }
    Ok(())
}
fn final_path(file: &File) -> io::Result<String> {
    let mut buf = vec![0u16; 32768];
    // SAFETY: live file, writable UTF-16 buffer, length in code units.
    let n = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    if n == 0 || n >= buf.len() {
        return Err(unsafe_path());
    }
    String::from_utf16(&buf[..n]).map_err(|_| unsafe_path())
}
/// The handle must name `path` itself. Ancestors are resolved first, so a
/// junction or OneDrive folder above the object does not count as a change.
fn matches_path(file: &File, path: &Path) -> io::Result<()> {
    let actual = final_path(file)?;
    let expected = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => fs::canonicalize(parent)?.join(name),
        _ => fs::canonicalize(path)?,
    };
    let expected = expected.to_str().ok_or_else(unsafe_path)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(unsafe_path());
    }
    Ok(())
}
/// Symbolic links and junctions redirect a name; cloud placeholders, WOF
/// compression and deduplication are ordinary file storage.
fn is_name_surrogate(file: &File) -> io::Result<bool> {
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(false);
    }
    // SAFETY: the structure has no invalid bit patterns; the handle is live.
    let tag = unsafe {
        let mut info: FILE_ATTRIBUTE_TAG_INFO = std::mem::zeroed();
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        info.ReparseTag
    };
    Ok(tag & 0x2000_0000 != 0)
}
/// Checks whether `path` itself is a symlink or directory junction (name
/// surrogate reparse point), without failing on OneDrive cloud placeholders or
/// WOF-compressed files/directories.
pub(in crate::installer) fn is_name_surrogate_path(path: &Path) -> io::Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
        return Ok(false);
    }
    let file = fs::OpenOptions::new()
        .access_mode(0x80) // FILE_READ_ATTRIBUTES
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FLAGS)
        .open(path)?;
    is_name_surrogate(&file)
}

pub(super) fn identity(file: &File) -> io::Result<[u64; 4]> {
    let meta = file.metadata()?;
    if is_name_surrogate(file)? {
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
    if meta.is_file() && info.nNumberOfLinks != 1 {
        return Err(unsafe_path());
    }
    Ok([
        info.dwVolumeSerialNumber as u64,
        info.nFileIndexHigh as u64,
        info.nFileIndexLow as u64,
        meta.creation_time(),
    ])
}

// Browsers, SmartScreen, cloud clients and scanners attach small metadata
// streams. Those are accepted; a large or unrecognized named stream can hide
// content outside the proof and is still refused.
const BENIGN_STREAMS: &[&str] = &[
    "zone.identifier",
    "smartscreen",
    "ms-properties",
    "oecustomproperty",
    "encryptable",
    "afp_afpinfo",
    "afp_resource",
    "com.dropbox.attrs",
    "com.dropbox.attributes",
    "{4c8cc155-6c1e-11d1-8e41-00c04fb9386d}",
];
const SMALL_STREAM_BYTES: i64 = 64 * 1024;

fn benign_stream(name: &str, size: i64) -> bool {
    let Some(name) = name
        .strip_prefix(':')
        .and_then(|n| n.strip_suffix(":$DATA"))
    else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    BENIGN_STREAMS.contains(&lower.as_str()) || (0..=SMALL_STREAM_BYTES).contains(&size)
}

fn no_extra_streams(file: &File, directory: bool) -> io::Result<()> {
    let mut buf = vec![0u64; 8192];
    // SAFETY: the aligned buffer receives a FILE_STREAM_INFO chain; every
    // entry offset and name length is bounds-checked before it is read.
    unsafe {
        let base = buf.as_mut_ptr().cast::<u8>();
        let len = std::mem::size_of_val(&buf[..]);
        if GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            base.cast(),
            len as u32,
        ) == 0
        {
            let error = io::Error::last_os_error();
            if directory && error.raw_os_error() == Some(38) {
                return Ok(());
            } // ERROR_HANDLE_EOF
            return Err(error);
        }
        let header = std::mem::offset_of!(FILE_STREAM_INFO, StreamName);
        let mut offset = 0usize;
        loop {
            if offset + header > len {
                return Err(unsafe_path());
            }
            let entry = base.add(offset).cast::<FILE_STREAM_INFO>();
            let name_bytes = (*entry).StreamNameLength as usize;
            if offset + header + name_bytes > len {
                return Err(unsafe_path());
            }
            let name = std::slice::from_raw_parts(
                std::ptr::addr_of!((*entry).StreamName).cast::<u16>(),
                name_bytes / 2,
            );
            let name = String::from_utf16(name).map_err(|_| unsafe_path())?;
            if name != "::$DATA" && !benign_stream(&name, (*entry).StreamSize) {
                return Err(unsafe_path());
            }
            match (*entry).NextEntryOffset as usize {
                0 => break,
                next => offset += next,
            }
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
/// Pin every component of `path` against rename. Only `path` itself is
/// verified as a plain directory; ancestors may be links or cloud folders.
pub(in crate::installer) fn pin_path(path: &Path, create: bool) -> io::Result<Vec<File>> {
    pin_chain(path, create, true)
}
fn pin_chain(path: &Path, create: bool, strict_leaf: bool) -> io::Result<Vec<File>> {
    validate(path)?;
    let mut pins = vec![];
    let chain = path.ancestors().collect::<Vec<_>>();
    for p in chain.into_iter().rev() {
        if create && !p.try_exists()? {
            fs::create_dir(p)?;
        }
        // LIST_DIRECTORY participates in share checks; attributes alone do not.
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        pins.push(if strict_leaf && p == path {
            open(p, true, 0, share)?
        } else {
            open_ancestor(p, share)?
        });
    }
    Ok(pins)
}
fn open_ancestor(path: &Path, share: u32) -> io::Result<File> {
    let f = File::options()
        .access_mode(ACCESS)
        .share_mode(share)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    if f.metadata()?.file_attributes() & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(unsafe_path());
    }
    Ok(f)
}
/// Pin the directories above a file. The file is the verified object, so its
/// parent may itself be a junction or cloud folder.
fn parents(path: &Path) -> io::Result<Vec<File>> {
    validate(path)?;
    pin_chain(path.parent().ok_or_else(unsafe_path)?, false, false)
}
fn digest(file: &File) -> io::Result<String> {
    let mut unbounded = u64::MAX;
    digest_within(file, &mut unbounded)
}
fn digest_within(mut file: &File, remaining: &mut u64) -> io::Result<String> {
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

/// Confirm the downloaded bytes immediately before handing them to an
/// installer. No handle is kept: self-extracting installers, scanners and
/// temp cleanup must be able to open, share and remove the file meanwhile.
pub(in crate::installer) fn verify_downloaded(path: &Path, sha: &str) -> io::Result<()> {
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(unsafe_path());
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    if !hex::encode(hash.finalize()).eq_ignore_ascii_case(sha) {
        return Err(io::Error::other("安装包内容与已校验的下载不一致"));
    }
    Ok(())
}

pub(in crate::installer) fn pin_program(path: &Path, expected: &str) -> io::Result<Vec<File>> {
    let mut pins = parents(path)?;
    let handle = open(path, false, 0, FILE_SHARE_READ)?;
    if digest(&handle)? != expected {
        return Err(unsafe_path());
    }
    pins.push(handle);
    Ok(pins)
}

pub(in crate::installer) fn file_proof(path: &Path) -> io::Result<String> {
    let _pins = parents(path)?;
    digest(&open(path, false, 0, FILE_SHARE_READ)?)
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
    if digest(&f)? != expected {
        return Err(unsafe_path());
    }
    rename(&f, dest)?;
    if preserve_created(&f, created).is_err()
        || verify(&f, dest, false).is_err()
        || digest(&f).as_deref().ok() != Some(expected)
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
    let mut budget = MAX_DIR_BYTES;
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
        hash.update(serde_json::to_vec(&(
            s,
            digest_within(&child, &mut budget)?,
        ))?);
    }
    Ok((hash.finalize().into(), MAX_DIR_BYTES - budget))
}
pub(super) fn directory(path: &Path, exclude: Option<&Path>) -> io::Result<([u8; 32], u64)> {
    let _origin = parents(path)?;
    let f = open(path, true, 0, FILE_SHARE_READ)?;
    snapshot(&f, path, exclude)
}
/// Deletes a leftover directory whose contents still match what the user
/// reviewed. The directory itself must not be a link or junction, and the
/// recursive delete clears read-only attributes without following links.
pub(super) fn delete_dir(path: &Path, expected: &[u8; 32]) -> io::Result<()> {
    {
        let _origin = parents(path)?;
        let f = open(path, true, 0, FILE_SHARE_READ)?;
        if snapshot(&f, path, None)?.0 != *expected {
            return Err(unsafe_path());
        }
    }
    if is_name_surrogate_path(path)? {
        return Err(unsafe_path());
    }
    crate::installer::protected::remove_dir_tree(path)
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

    fn deny_fixture_access(path: &Path, acl: &std::ffi::CStr) {
        use windows_sys::Win32::{
            Foundation::LocalFree,
            Security::{
                Authorization::{
                    ConvertStringSecurityDescriptorToSecurityDescriptorA, SDDL_REVISION_1,
                },
                SetKernelObjectSecurity, DACL_SECURITY_INFORMATION,
            },
        };
        let file = File::options()
            .access_mode(WRITE_DAC)
            .custom_flags(FLAGS)
            .open(path)
            .unwrap();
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
    fn lifecycle_guard_windows_preview_checks_creation_rights_without_writing() {
        use crate::installer::single_file::check_install_dir;
        let tmp = yezi_net::test_support::private_tempdir();
        let dir = tmp.path().join("denied");
        fs::create_dir(&dir).unwrap();
        // FILE_ADD_FILE and FILE_ADD_SUBDIRECTORY are denied on this directory only.
        deny_fixture_access(
            &dir,
            c"D:P(D;;0x6;;;WD)(A;;FA;;;OW)(A;;FA;;;BA)(A;;FA;;;SY)",
        );
        assert_eq!(
            File::create_new(dir.join("probe")).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(check_install_dir(&dir).is_err());
        assert!(check_install_dir(&dir.join("future")).is_err());
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
    }

    #[test]
    fn lifecycle_guard_windows_portable_parent_only_needs_subdirectory_access() {
        use crate::installer::{paths::preview_install_dir, InstallPlacement};
        let tmp = yezi_net::test_support::private_tempdir();
        let dir = tmp.path().join("apps");
        fs::create_dir(&dir).unwrap();
        deny_fixture_access(
            &dir,
            c"D:P(D;;0x2;;;WD)(A;;FA;;;OW)(A;;FA;;;BA)(A;;FA;;;SY)",
        );
        let asset = yezi_model::models::InstallLocationAsset {
            name: "tool.zip".into(),
            kind: "portable_zip".into(),
            os: "windows".into(),
        };
        let preview =
            |placement| preview_install_dir("owner/tool", placement, dir.to_str(), None, &asset);
        assert!(preview(InstallPlacement::Shared).is_err());
        assert_eq!(
            preview(InstallPlacement::Portable).unwrap(),
            Some(dir.join("owner-tool"))
        );
        assert!(fs::read_dir(dir).unwrap().next().is_none());
    }

    #[test]
    fn quarantine_and_restore_do_not_require_write_attributes_for_unchanged_times() {
        let dir = yezi_net::test_support::private_tempdir();
        let live = dir.path().join("tool.exe");
        let backup = dir.path().join("backup");
        fs::write(&live, b"program").unwrap();
        deny_fixture_access(
            &live,
            c"D:P(D;;0x100;;;WD)(A;;FA;;;OW)(A;;FA;;;BA)(A;;FA;;;SY)",
        );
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
    fn reviewed_leftover_directory_is_deleted_only_while_unchanged() {
        let dir = yezi_net::test_support::private_tempdir();
        let tree = dir.path().join("leftover");
        fs::create_dir_all(&tree).unwrap();
        fs::write(tree.join("LICENSE"), b"state").unwrap();
        let (hash, _) = directory(&tree, None).unwrap();
        fs::write(tree.join("late.txt"), b"added after review").unwrap();
        assert!(delete_dir(&tree, &hash).is_err());
        assert!(tree.join("late.txt").exists());
        fs::remove_file(tree.join("late.txt")).unwrap();
        delete_dir(&tree, &hash).unwrap();
        assert!(!tree.exists());
        // Nothing is moved into a private store.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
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

    #[test]
    fn download_metadata_streams_pass_but_hidden_payload_streams_do_not() {
        let dir = yezi_net::test_support::private_tempdir();
        let path = dir.path().join("setup.exe");
        fs::write(&path, b"program").unwrap();
        let mut zone = path.as_os_str().to_owned();
        zone.push(":Zone.Identifier");
        fs::write(&zone, "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let mut screen = path.as_os_str().to_owned();
        screen.push(":SmartScreen");
        fs::write(&screen, "Anaheim").unwrap();
        file_proof(&path).unwrap();
        let mut hidden = path.as_os_str().to_owned();
        hidden.push(":payload");
        fs::write(&hidden, vec![0u8; 128 * 1024]).unwrap();
        assert!(file_proof(&path).is_err());
    }

    #[test]
    fn a_download_larger_than_256_mib_is_verified_and_proved() {
        let dir = yezi_net::test_support::private_tempdir();
        let path = dir.path().join("large-setup.exe");
        File::create(&path)
            .unwrap()
            .set_len(257 * 1024 * 1024)
            .unwrap();
        // SHA-256 of 257 MiB of zero bytes.
        let sha = "053eadfdec682cf16f3f8704c7609c57868dd75765e08dc5a7491f5d06bcb74d";
        verify_downloaded(&path, sha).unwrap();
        assert!(verify_downloaded(&path, &"0".repeat(64)).is_err());
        file_proof(&path).unwrap();
    }

    #[test]
    fn junction_ancestors_are_accepted_but_a_junction_target_is_not() {
        let dir = yezi_net::test_support::private_tempdir();
        let real = dir.path().join("real");
        fs::create_dir(&real).unwrap();
        fs::write(real.join("tool.exe"), b"program").unwrap();
        let link = dir.path().join("OneDrive");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .unwrap();
        assert!(status.status.success(), "{status:?}");
        let through = link.join("tool.exe");
        let proof = file_proof(&through).unwrap();
        assert_eq!(file_proof(&real.join("tool.exe")).unwrap(), proof);
        assert!(pin_path(&link, false).is_err());
        assert!(open(&link, true, REMOVE, FILE_SHARE_READ).is_err());
        assert!(pin_path(&real, false).is_ok());
    }

    #[test]
    fn verified_download_is_not_held_open_for_the_installer() {
        let dir = yezi_net::test_support::private_tempdir();
        let path = dir.path().join("setup.msi");
        fs::write(&path, b"package").unwrap();
        let sha = hex::encode(Sha256::digest(b"package"));
        verify_downloaded(&path, &sha).unwrap();
        // No pin remains: an installer may rewrite or delete its own file.
        fs::write(&path, b"changed").unwrap();
        assert!(verify_downloaded(&path, &sha).is_err());
        fs::remove_file(&path).unwrap();
    }
}
