//! Read-only diagnostic for a historical package path. The path, full name
//! and the current user's OS registration must agree; none grants activation
//! or removal authority.
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    Storage::Packaging::Appx::{
        GetPackagePathByFullName, GetPackagesByPackageFamily, PackageFamilyNameFromFullName,
    },
};

fn field(mut read: impl FnMut(*mut u32, *mut u16) -> u32) -> Option<Vec<u16>> {
    let mut length = 0;
    if read(&mut length, null_mut()) != ERROR_INSUFFICIENT_BUFFER || !(2..=32768).contains(&length)
    {
        return None;
    }
    let mut buf = vec![0; length as usize];
    if read(&mut length, buf.as_mut_ptr()) != 0 {
        return None;
    }
    let value = buf.get(..length as usize)?;
    let (&0, text) = value.split_last()? else {
        return None;
    };
    (!text.is_empty() && !text.contains(&0)).then(|| value.to_vec())
}
fn current_user_has(family: &[u16], full: &[u16]) -> bool {
    let (mut count, mut len) = (0, 0);
    // The OS returns UTF-16 strings in our supplied buffer, with a separate
    // array of offsets-as-pointers. Do not follow pointers into other memory.
    if unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            null_mut(),
            &mut len,
            null_mut(),
        )
    } != ERROR_INSUFFICIENT_BUFFER
        || !(1..=256).contains(&count)
        || !(1..=65536).contains(&len)
    {
        return false;
    }
    let mut ptrs = vec![null_mut(); count as usize];
    let mut buf = vec![0u16; len as usize];
    if unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            ptrs.as_mut_ptr(),
            &mut len,
            buf.as_mut_ptr(),
        )
    } != 0
    {
        return false;
    }
    let Some(buf) = buf.get(..len as usize) else {
        return false;
    };
    let Some(ptrs) = ptrs.get(..count as usize) else {
        return false;
    };
    ptrs.iter().any(|p| {
        let Some(delta) = (*p as usize).checked_sub(buf.as_ptr() as usize) else {
            return false;
        };
        delta.is_multiple_of(2)
            && buf
                .get(delta / 2..)
                .is_some_and(|tail| tail.starts_with(full))
    })
}
pub(in crate::installer) fn registered_family(target: &Path) -> Option<String> {
    if !target.is_absolute() {
        return None;
    }
    let target = std::fs::canonicalize(target).ok()?;
    for ancestor in target.ancestors().take(32) {
        let Some(leaf) = ancestor.file_name() else {
            continue;
        };
        let full: Vec<u16> = leaf.encode_wide().chain(Some(0)).collect();
        if full.len() > 256 || full.len() < 2 || full.contains(&u16::from(b'\\')) {
            continue;
        }
        let Some(family) =
            field(|len, buf| unsafe { PackageFamilyNameFromFullName(full.as_ptr(), len, buf) })
        else {
            continue;
        };
        let registered =
            field(|len, buf| unsafe { GetPackagePathByFullName(full.as_ptr(), len, buf) })?;
        let dir = PathBuf::from(OsString::from_wide(&registered[..registered.len() - 1]));
        if dir.canonicalize().ok()?.as_path() == ancestor && current_user_has(&family, &full) {
            return String::from_utf16(&family[..family.len() - 1]).ok();
        }
    }
    None
}
