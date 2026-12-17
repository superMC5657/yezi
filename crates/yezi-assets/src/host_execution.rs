//! Passive, local CPU compatibility observations. Never launch a guest chip
//! probe (which may open the operating system's emulator installation dialog).
use super::TargetHost;

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn observe(process: TargetHost) -> TargetHost {
    process
}

#[cfg(target_os = "macos")]
pub(crate) fn observe(process: TargetHost) -> TargetHost {
    use super::{DetectedArch as Arch, DetectedOs};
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
    if result == 0 && size == std::mem::size_of_val(&translated) && translated == 1 {
        TargetHost::new(DetectedOs::MacOS, Arch::Aarch64).with_confirmed_guest(Arch::X86_64)
    } else {
        process
    }
}

#[cfg(windows)]
pub(crate) fn observe(process: TargetHost) -> TargetHost {
    use super::DetectedArch as Arch;
    use windows_sys::Win32::{
        Foundation::HANDLE,
        System::{
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
            Threading::GetCurrentProcess,
        },
    };
    type ProcessFacts = unsafe extern "system" fn(HANDLE, *mut u16, *mut u16) -> i32;
    type GuestFacts = unsafe extern "system" fn(u16, *mut i32) -> i32;
    type MachineFacts = unsafe extern "system" fn(u16, *mut u32) -> i32;
    const X86: u16 = 0x014c;
    const X64: u16 = 0x8664;
    const ARM64: u16 = 0xaa64;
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
            if let Some(arch) = match native {
                X86 => Some(Arch::X86),
                X64 => Some(Arch::X86_64),
                ARM64 => Some(Arch::Aarch64),
                _ => None,
            } {
                host = TargetHost::new(process.os, arch).with_confirmed_guest(process.arch);
            }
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
