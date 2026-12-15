//! One-shot polkit entry point. Install as a root-owned, non-setuid system executable.
//! No desktop settings, shell command, file path or package-manager options are accepted.
#[cfg(target_os = "linux")]
pub mod policy;
#[cfg(target_os = "linux")]
mod system;
#[cfg(target_os = "linux")]
mod transaction;

#[cfg(target_os = "linux")]
fn guard() -> Result<(), i32> {
    use policy::*;
    use rustix::fs::{fcntl_lock, FlockOperation};
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
    use system::{command, trusted, Native};

    if !rustix::process::geteuid().is_root() || !rustix::process::getuid().is_root() {
        return Err(FAILED);
    }
    let argv = std::env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| STALE))
        .collect::<Result<Vec<_>, _>>()?;
    let lock = "/var/lib/dpkg/lock-frontend";
    trusted(lock, false).map_err(|_| BUSY)?;
    let frontend = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(lock)
        .map_err(|_| BUSY)?;
    fcntl_lock(&frontend, FlockOperation::NonBlockingLockExclusive).map_err(|_| BUSY)?;
    transaction::perform(&Native, &argv, |pkg, purge| {
        trusted(DPKG, true).map_err(|_| FAILED)?;
        // dpkg takes the backend lock itself. Keep the frontend lock in this parent
        // until all maintenance scripts exit. Never force a transaction or kill dpkg.
        let result = command(DPKG)
            .env("DPKG_FRONTEND_LOCKED", "1")
            .args([
                "--root=/",
                "--admindir=/var/lib/dpkg",
                if purge { "--purge" } else { "--remove" },
                "--",
                pkg,
            ])
            .status()
            .map_err(|_| FAILED)?;
        if !result.success() {
            return Err(FAILED);
        }
        Ok(())
    })
}

fn main() {
    #[cfg(target_os = "linux")]
    if let Err(code) = guard() {
        std::process::exit(code)
    }
    #[cfg(not(target_os = "linux"))]
    std::process::exit(1)
}
