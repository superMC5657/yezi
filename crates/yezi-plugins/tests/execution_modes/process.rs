//! OS controls for the disposable comparison processes only.
use std::{
    ffi::OsStr,
    io,
    mem::{size_of, zeroed},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{LocalFree, HANDLE, WAIT_OBJECT_0},
    Security::{
        Authorization::ConvertSidToStringSidW,
        FreeSid, GetTokenInformation,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile},
        TokenIsAppContainer, PSID, SECURITY_CAPABILITIES, TOKEN_QUERY,
    },
    System::{
        JobObjects::*,
        ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::*,
    },
};

#[track_caller]
fn check(ok: i32) {
    assert_ne!(ok, 0, "{}", io::Error::last_os_error());
}

fn wide(value: impl AsRef<OsStr>) -> Vec<u16> {
    value.as_ref().encode_wide().chain([0]).collect()
}

#[track_caller]
fn handle(h: HANDLE) -> OwnedHandle {
    assert!(!h.is_null(), "{}", io::Error::last_os_error());
    // Each call consumes a fresh handle returned by the OS.
    unsafe { OwnedHandle::from_raw_handle(h) }
}

pub struct Process(OwnedHandle);
impl Process {
    pub fn observe(pid: u32) -> Self {
        Self(handle(unsafe {
            OpenProcess(
                PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        }))
    }
    pub fn peak_kib(&self) -> usize {
        let mut stats: PROCESS_MEMORY_COUNTERS = unsafe { zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        check(unsafe { GetProcessMemoryInfo(self.0.as_raw_handle(), &mut stats, size) });
        stats.PeakWorkingSetSize / 1024
    }
    pub fn stopped(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), ms) == WAIT_OBJECT_0 }
    }
    pub fn exit_code(&self) -> u32 {
        let mut result = 0;
        check(unsafe { GetExitCodeProcess(self.0.as_raw_handle(), &mut result) });
        result
    }
    fn container(&self) -> bool {
        let mut token = null_mut();
        check(unsafe { OpenProcessToken(self.0.as_raw_handle(), TOKEN_QUERY, &mut token) });
        let token = handle(token);
        let mut value = 0u32;
        let mut len = 0;
        check(unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenIsAppContainer,
                (&raw mut value).cast(),
                size_of::<u32>() as u32,
                &mut len,
            )
        });
        value != 0
    }
}

// Only delete a profile successfully created by this invocation. Never reuse
// an existing name, enable capabilities or change the machine loopback policy.
pub struct Container {
    sid: PSID,
    name: Vec<u16>,
}
impl Drop for Container {
    fn drop(&mut self) {
        unsafe {
            FreeSid(self.sid);
        }
        let result = unsafe { DeleteAppContainerProfile(self.name.as_ptr()) };
        if result != 0 {
            let name = String::from_utf16_lossy(&self.name[..self.name.len() - 1]);
            eprintln!("Temporary profile cleanup failed for {name}: {result:#x}");
            if !std::thread::panicking() {
                panic!("temporary AppContainer profile still in use")
            }
        }
    }
}
impl Container {
    pub fn grant_fixture(dir: &Path) -> Self {
        let name = wide(format!("yezi.lab.{}", uuid::Uuid::new_v4().simple()));
        let mut sid = null_mut();
        assert_eq!(
            unsafe {
                CreateAppContainerProfile(
                    name.as_ptr(),
                    name.as_ptr(),
                    name.as_ptr(),
                    null(),
                    0,
                    &mut sid,
                )
            },
            0
        );
        let container = Self { sid, name };
        let mut string = null_mut();
        check(unsafe { ConvertSidToStringSidW(container.sid, &mut string) });
        let sid = unsafe {
            let mut len = 0;
            while *string.add(len) != 0 {
                len += 1
            }
            let v = String::from_utf16(std::slice::from_raw_parts(string, len)).unwrap();
            LocalFree(string.cast());
            v
        };
        let grant = |path: &Path, operation: &str, rule: &str| {
            let tool =
                Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/icacls.exe");
            let status = Command::new(tool)
                .creation_flags(CREATE_NO_WINDOW)
                .arg(path)
                .args([operation, rule, "/Q"])
                .output()
                .unwrap();
            assert!(
                status.status.success(),
                "temporary ACL: {}",
                String::from_utf8_lossy(&status.stderr)
            );
        };
        grant(dir, "/grant", &format!("*{sid}:(OI)(CI)RX"));
        let out = dir.join("out");
        grant(&out, "/grant", &format!("*{sid}:(OI)(CI)M"));
        grant(&out, "/setintegritylevel", "(OI)(CI)L");
        container
    }
}

struct Attributes<'a>(Vec<usize>, std::marker::PhantomData<&'a ()>);
impl<'a> Attributes<'a> {
    fn new(count: u32) -> Self {
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes) };
        assert!(bytes > 0);
        let mut list = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        check(unsafe {
            InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), count, 0, &mut bytes)
        });
        Self(list, std::marker::PhantomData)
    }
    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }
    // Attribute values are borrowed by Windows. Keep them live through CreateProcess.
    fn bind<T>(&mut self, key: u32, value: &'a T) {
        check(unsafe {
            UpdateProcThreadAttribute(
                self.pointer(),
                0,
                key as usize,
                std::ptr::from_ref(value).cast(),
                size_of::<T>(),
                null_mut(),
                null(),
            )
        });
    }
}
impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.pointer()) }
    }
}

fn single_process_job() -> OwnedHandle {
    let job = handle(unsafe { CreateJobObjectW(null(), null()) });
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    check(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    });
    job
}

/// Both trials get a cleanup job. Only the TS process gets an AppContainer token.
/// The WebAssembly trial guards the module by offering zero imports.
pub fn start(dir: &Path, container: Option<&Container>) -> (OwnedHandle, Process) {
    let job = single_process_job();
    let jobs = [job.as_raw_handle()];
    let caps = SECURITY_CAPABILITIES {
        AppContainerSid: container.map_or(null_mut(), |c| c.sid),
        Capabilities: null_mut(),
        CapabilityCount: 0,
        Reserved: 0,
    };
    let mut attributes = Attributes::new(if container.is_some() { 2 } else { 1 });
    attributes.bind(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs);
    if container.is_some() {
        attributes.bind(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)
    }
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.pointer();
    let exe = dir.join("bun.exe");
    let runner = if container.is_some() {
        "container"
    } else {
        "module"
    };
    let mut cmd = wide(format!(
        r#""{}" --no-install --no-env-file ./run.ts {runner}"#,
        exe.display()
    ));
    let root = std::env::var("SystemRoot").unwrap();
    let out = dir.join("out");
    let out = out.display();
    let env=wide(format!("APPDATA={out}\0HOME={out}\0LOCALAPPDATA={out}\0SystemRoot={root}\0TEMP={out}\0TMP={out}\0USERPROFILE={out}\0"));
    let mut pi: PROCESS_INFORMATION = unsafe { zeroed() };
    // No inherited handles. Verify both independent controls before the first instruction.
    check(unsafe {
        CreateProcessW(
            wide(exe).as_ptr(),
            cmd.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT
                | CREATE_SUSPENDED,
            env.as_ptr().cast(),
            wide(dir).as_ptr(),
            &startup.StartupInfo,
            &mut pi,
        )
    });
    let process = Process(handle(pi.hProcess));
    let thread = handle(pi.hThread);
    let mut in_job = 0;
    check(unsafe { IsProcessInJob(process.0.as_raw_handle(), job.as_raw_handle(), &mut in_job) });
    assert_eq!(in_job, 1);
    assert_eq!(process.container(), container.is_some());
    assert_eq!(unsafe { ResumeThread(thread.as_raw_handle()) }, 1);
    (job, process)
}
