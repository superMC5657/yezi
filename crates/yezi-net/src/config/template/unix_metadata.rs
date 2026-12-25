//! Replacing a user configuration must preserve ownership and access controls.
use rustix::fs::{fchown, Gid};
use std::{
    fs::File,
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
};

#[derive(PartialEq, Eq)]
pub(super) struct Metadata {
    uid: u32,
    gid: u32,
    mode: u32,
    #[cfg(not(target_vendor = "apple"))]
    attributes: std::collections::BTreeMap<Vec<u8>, Vec<u8>>,
}

impl Metadata {
    pub(super) fn read(file: &File) -> io::Result<Self> {
        let meta = file.metadata()?;
        Ok(Self {
            uid: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode(),
            #[cfg(not(target_vendor = "apple"))]
            attributes: attributes(file)?,
        })
    }

    pub(super) fn copy_to(&self, source: &File, staged: &File) -> io::Result<()> {
        let dest = staged.metadata()?;
        if dest.uid() != self.uid {
            return Err(io::Error::other("config belongs to another user"));
        }
        if dest.gid() != self.gid {
            fchown(staged, None, Some(Gid::from_raw(self.gid)))?;
        }
        staged.set_permissions(std::fs::Permissions::from_mode(self.mode))?;
        #[cfg(target_vendor = "apple")]
        {
            use std::os::fd::AsRawFd;
            // SAFETY: both descriptors stay open, and only metadata is copied.
            let result = unsafe {
                libc::fcopyfile(
                    source.as_raw_fd(),
                    staged.as_raw_fd(),
                    std::ptr::null_mut(),
                    libc::COPYFILE_ACL | libc::COPYFILE_XATTR,
                )
            };
            if result != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        #[cfg(not(target_vendor = "apple"))]
        {
            use rustix::fs::{fsetxattr, XattrFlags};
            let inherited = attributes(staged)?;
            // The POSIX access ACL is an extended attribute on Linux.
            for (name, value) in &self.attributes {
                if inherited.get(name) != Some(value) {
                    fsetxattr(staged, name.as_slice(), value, XattrFlags::empty())?;
                }
            }
        }
        if Self::read(staged)? != *self || Self::read(source)? != *self {
            return Err(io::Error::other("config metadata could not be preserved"));
        }
        Ok(())
    }
}

#[cfg(not(target_vendor = "apple"))]
fn attributes(file: &File) -> io::Result<std::collections::BTreeMap<Vec<u8>, Vec<u8>>> {
    use rustix::fs::{fgetxattr, fgetxattr_query, flistxattr, flistxattr_query};
    let mut attrs = std::collections::BTreeMap::new();
    let mut names = vec![0u8; flistxattr_query(file)?];
    if flistxattr(file, names.as_mut_slice())? != names.len() {
        return Err(io::Error::other("config attribute names changed"));
    }
    for name in names.split(|b| *b == 0).filter(|s| !s.is_empty()) {
        let mut bytes = vec![0u8; fgetxattr_query(file, name)?];
        if fgetxattr(file, name, bytes.as_mut_slice())? != bytes.len() {
            return Err(io::Error::other("config attribute changed"));
        }
        attrs.insert(name.to_vec(), bytes);
    }
    Ok(attrs)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rustix::fs::{fsetxattr, XattrFlags};

    #[test]
    fn copies_user_attributes_and_access_acl() {
        let source = tempfile::tempfile().unwrap();
        let dest = tempfile::tempfile().unwrap();
        fsetxattr(&source, "user.yezi.test", b"editor", XattrFlags::empty()).unwrap();
        // ACL v2: owner rw, named user r, owning group r, mask r, other none.
        let mut acl = 2u32.to_le_bytes().to_vec();
        for (tag, perm, id) in [
            (1u16, 6u16, u32::MAX),
            (2, 4, 65534),
            (4, 4, u32::MAX),
            (16, 4, u32::MAX),
            (32, 0, u32::MAX),
        ] {
            acl.extend(tag.to_le_bytes());
            acl.extend(perm.to_le_bytes());
            acl.extend(id.to_le_bytes());
        }
        if let Err(err) = fsetxattr(
            &source,
            "system.posix_acl_access",
            &acl,
            XattrFlags::empty(),
        ) {
            assert_eq!(err, rustix::io::Errno::NOTSUP);
        }
        let original = Metadata::read(&source).unwrap();
        original.copy_to(&source, &dest).unwrap();
        assert!(Metadata::read(&dest).unwrap() == original);
    }
}
