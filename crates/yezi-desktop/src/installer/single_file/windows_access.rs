use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{LocalFree, ERROR_NO_TOKEN},
    Security::{
        AccessCheck,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DuplicateToken, SecurityIdentification, DACL_SECURITY_INFORMATION, GENERIC_MAPPING,
        GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, TOKEN_DUPLICATE,
        TOKEN_QUERY,
    },
    Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    },
    System::Threading::{GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken},
};

fn effective_token() -> io::Result<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: each successful call returns an owned handle. AccessCheck requires
    // an impersonation token even when the thread uses the process identity.
    unsafe {
        if OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_NO_TOKEN as i32) {
                return Err(error);
            }
            let mut process = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut process) == 0 {
                return Err(io::Error::last_os_error());
            }
            let process = OwnedHandle::from_raw_handle(process);
            if DuplicateToken(process.as_raw_handle(), SecurityIdentification, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(OwnedHandle::from_raw_handle(token))
    }
}

// Opening a directory requires FILE_FLAG_BACKUP_SEMANTICS. With backup/restore
// privileges that open can succeed even when ordinary child creation is denied.
pub(super) fn check_creation_rights(directory: &File, access: u32) -> io::Result<()> {
    let token = effective_token()?;
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    let mut descriptor = null_mut();
    // SAFETY: the handles remain live, GetSecurityInfo owns the output allocation
    // until LocalFree, and AccessCheck receives the size of the output buffer.
    unsafe {
        let status = GetSecurityInfo(
            directory.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let mut privileges: PRIVILEGE_SET = std::mem::zeroed();
        let mut size = std::mem::size_of_val(&privileges) as u32;
        let mut granted = 0;
        let mut allowed = 0;
        let result = if AccessCheck(
            descriptor,
            token.as_raw_handle(),
            access,
            &mapping,
            &mut privileges,
            &mut size,
            &mut granted,
            &mut allowed,
        ) == 0
        {
            Err(io::Error::last_os_error())
        } else if allowed == 0 {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        };
        LocalFree(descriptor);
        result
    }
}
