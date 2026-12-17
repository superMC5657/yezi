//! Passive, local CPU compatibility observations. Never launch a guest chip
//! probe (which may open the operating system's emulator installation dialog).
use yezi_assets::TargetHost;

/// Snapshot actual desktop execution capabilities without starting a process.
pub fn local_target_host() -> TargetHost {
    observe(TargetHost::current())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn observe(process: TargetHost) -> TargetHost {
    process
}

#[cfg(target_os = "macos")]
fn observe(process: TargetHost) -> TargetHost {
    use yezi_assets::DetectedArch as Arch;
    if process.arch != Arch::X86_64 {
        return process;
    }
    let mut translated: libc::c_int = 0;
    let mut size = std::mem::size_of_val(&translated);
    // A successful read describes THIS process. File presence or PATH cannot
    // prove that an Intel guest can run on this particular Apple Silicon Mac.
    let result = unsafe {
        libc::sysctlbyname(
            c"sysctl.proc_translated".as_ptr(),
            (&mut translated as *mut libc::c_int).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    mac_process_facts(
        process,
        result == 0 && size == std::mem::size_of_val(&translated) && translated == 1,
    )
}

#[cfg(any(target_os = "macos", test))]
fn mac_process_facts(process: TargetHost, translated: bool) -> TargetHost {
    use yezi_assets::{DetectedArch as Arch, DetectedOs};
    if translated && process.os == DetectedOs::MacOS && process.arch == Arch::X86_64 {
        TargetHost::new(DetectedOs::MacOS, Arch::Aarch64).with_confirmed_guest(Arch::X86_64)
    } else {
        process
    }
}

#[cfg(any(windows, test))]
const X86: u16 = 0x014c;
#[cfg(any(windows, test))]
const X64: u16 = 0x8664;
#[cfg(any(windows, test))]
const ARM64: u16 = 0xaa64;

#[cfg(any(windows, test))]
fn windows_process_facts(process: TargetHost, guest: u16, native: u16) -> TargetHost {
    use yezi_assets::{DetectedArch as Arch, DetectedOs};
    let arch = |machine| match machine {
        X86 => Some(Arch::X86),
        X64 => Some(Arch::X86_64),
        ARM64 => Some(Arch::Aarch64),
        _ => None,
    };
    let Some(native) = arch(native) else {
        return process;
    };
    if process.os != DetectedOs::Windows
        || (guest == 0 && native != process.arch)
        || (guest != 0 && (arch(guest) != Some(process.arch) || native == process.arch))
    {
        return process;
    }
    TargetHost::new(process.os, native).with_confirmed_guest(process.arch)
}

#[cfg(windows)]
fn observe(process: TargetHost) -> TargetHost {
    use windows_sys::Win32::{
        Foundation::HANDLE,
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Threading::GetCurrentProcess,
        },
    };
    use yezi_assets::DetectedArch as Arch;
    type ProcessFacts = unsafe extern "system" fn(HANDLE, *mut u16, *mut u16) -> i32;
    type GuestFacts = unsafe extern "system" fn(u16, *mut i32) -> i32;
    type MachineFacts = unsafe extern "system" fn(u16, *mut u32) -> i32;
    let name: Vec<u16> = "kernel32.dll".encode_utf16().chain(Some(0)).collect();
    // Retrieve an already-loaded system module, not a DLL searched by path.
    let kernel = unsafe { GetModuleHandleW(name.as_ptr()) };
    if kernel.is_null() {
        return process;
    }
    let proc = unsafe { GetProcAddress(kernel, c"IsWow64Process2".as_ptr().cast()) };
    let mut host = process;
    if let Some(proc) = proc {
        // The dynamically resolved function uses the documented Win32 system ABI.
        let query = unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, ProcessFacts>(proc)
        };
        let (mut guest, mut native) = (0, 0);
        if unsafe { query(GetCurrentProcess(), &mut guest, &mut native) } != 0 {
            host = windows_process_facts(process, guest, native);
        }
    }
    let attributes = unsafe { GetProcAddress(kernel, c"GetMachineTypeAttributes".as_ptr().cast()) };
    let wow = unsafe { GetProcAddress(kernel, c"IsWow64GuestMachineSupported".as_ptr().cast()) };
    for (machine, arch) in [(X86, Arch::X86), (X64, Arch::X86_64)] {
        if host.arch == arch {
            continue;
        }
        let enabled = if let Some(entry) = attributes {
            let query = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, MachineFacts>(entry)
            };
            let mut attrs = 0;
            unsafe { query(machine, &mut attrs) >= 0 && attrs & 1 != 0 } // UserEnabled
        } else if let Some(entry) = wow {
            let query = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, GuestFacts>(entry)
            };
            let mut yes = 0;
            unsafe { query(machine, &mut yes) >= 0 && yes != 0 }
        } else {
            false
        };
        if enabled {
            host = host.with_confirmed_guest(arch);
        }
    }
    host
}

#[cfg(test)]
mod tests {
    use super::*;
    use yezi_assets::{DetectedArch as Arch, DetectedOs as Os};

    #[test]
    fn passive_facts_preserve_native_and_only_confirm_observed_guests() {
        let win = TargetHost::new(Os::Windows, Arch::X86_64);
        assert_eq!(windows_process_facts(win, 0, X64), win);
        assert_eq!(windows_process_facts(win, X86, ARM64), win);
        assert_eq!(windows_process_facts(win, X64, 0), win);
        let arm = windows_process_facts(win, X64, ARM64);
        assert_eq!(arm.arch, Arch::Aarch64);
        assert!(arm.supports_guest(Arch::X86_64));
        assert!(!arm.supports_guest(Arch::X86));
        let mac = TargetHost::new(Os::MacOS, Arch::X86_64);
        let translated = mac_process_facts(mac, true);
        assert_eq!(translated.arch, Arch::Aarch64);
        assert!(translated.supports_guest(Arch::X86_64));
        assert_eq!(mac_process_facts(mac, false), mac);
        let native_mac = TargetHost::new(Os::MacOS, Arch::Aarch64);
        assert!(!mac_process_facts(native_mac, false).supports_guest(Arch::X86_64));
        let linux = TargetHost::new(Os::Linux, Arch::X86_64);
        assert_eq!(mac_process_facts(linux, true), linux);
        assert_eq!(windows_process_facts(linux, X64, ARM64), linux);
    }
}
