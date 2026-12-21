#[cfg(windows)]
pub(in crate::installer) mod app_package;
#[cfg(windows)]
pub(in crate::installer) mod appx_native;
#[cfg(target_os = "windows")]
use super::InstallOutcome;
#[cfg(target_os = "windows")]
use crate::installer::pe_sniff::{silent_args_for_setup_kind, sniff_setup_kind_from_file};
#[cfg(target_os = "windows")]
use std::path::Path;

/// 进程句柄 RAII 包装：析构时关闭非空句柄，避免泄露或双重关闭（内核句柄进程级有效，跨线程等待安全）。
#[cfg(target_os = "windows")]
pub(crate) struct OwnedProcessHandle(pub(crate) windows_sys::Win32::Foundation::HANDLE);
#[cfg(target_os = "windows")]
unsafe impl Send for OwnedProcessHandle {}
#[cfg(target_os = "windows")]
unsafe impl Sync for OwnedProcessHandle {}

#[cfg(target_os = "windows")]
impl OwnedProcessHandle {
    pub(crate) fn raw(&self) -> windows_sys::Win32::Foundation::HANDLE {
        self.0
    }
}

#[cfg(target_os = "windows")]
impl Drop for OwnedProcessHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 句柄由系统创建且仅在此处关闭一次。
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

/// Only pre-spawn ERROR_ELEVATION_REQUIRED is eligible for the interactive
/// system verb. A returned exit code never enters this branch.
#[cfg(any(test, windows))]
fn setup_handoff_parameters(error: Option<i32>, args: &[String]) -> Option<String> {
    if error != Some(740) {
        return None;
    }
    // The application's known installer switches are single ASCII arguments.
    // Reject unknown syntax rather than reinterpreting it in the shell.
    args.iter()
        .all(|arg| {
            !arg.is_empty()
                && arg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b))
        })
        .then(|| args.join(" "))
}

#[test]
fn windows_elevation_only_after_createprocess_refusal_preserves_arguments() {
    let args = vec!["/NORESTART".to_string()];
    assert_eq!(
        setup_handoff_parameters(Some(740), &args).as_deref(),
        Some("/NORESTART")
    );
    assert_eq!(
        setup_handoff_parameters(Some(740), &[]).as_deref(),
        Some("")
    );
    assert_eq!(setup_handoff_parameters(Some(1223), &args), None);
    assert_eq!(setup_handoff_parameters(None, &args), None);
    assert_eq!(
        setup_handoff_parameters(Some(740), &["not a fixed switch".into()]),
        None
    );
}

#[cfg(target_os = "windows")]
async fn shell_execute_wait(
    file: &str,
    verb: &str,
    params: &str,
    action_label: &str,
) -> crate::AppResult<std::process::ExitStatus> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::ExitStatusExt;
    use std::sync::Arc;
    use windows_sys::Win32::Foundation::{GetLastError, WAIT_FAILED, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    let launched: Arc<OwnedProcessHandle> = {
        let file_w = to_wide(file);
        let verb_w = to_wide(verb);
        let params_w = to_wide(params);
        // SAFETY: 全零值对 SHELLEXECUTEINFOW 合法（指针字段为 null）。
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb_w.as_ptr();
        info.lpFile = file_w.as_ptr();
        if !params.is_empty() {
            info.lpParameters = params_w.as_ptr();
        }
        info.nShow = 1; // SW_SHOWNORMAL

        // SAFETY: info 已初始化，宽字符串缓冲存活到本次调用结束。
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            let err = unsafe { GetLastError() };
            if err == 1223 {
                return Err(crate::AppError::AuthorizationCancelled);
            }
            return Err(format!(
                "调起{}失败 (Windows 错误码 {}): {}",
                action_label, err, file
            )
            .into());
        }
        Arc::new(OwnedProcessHandle(info.hProcess))
    };

    if launched.raw().is_null() {
        return Err(crate::AppError::InstallNeedsVerification);
    }

    loop {
        let handle = Arc::clone(&launched);
        let (wa, err) = tokio::task::spawn_blocking(move || {
            // SAFETY: Arc 持有期间句柄不会被关闭。
            let wa = unsafe { WaitForSingleObject(handle.raw(), 500) };
            let err = if wa == WAIT_FAILED {
                unsafe { GetLastError() }
            } else {
                0
            };
            (wa, err)
        })
        .await
        .map_err(|_| crate::AppError::InstallNeedsVerification)?;
        if wa == WAIT_FAILED {
            log::warn!("等待{}进程失败 (Windows 错误码 {})", action_label, err);
            return Err(crate::AppError::InstallNeedsVerification);
        }
        if wa != WAIT_TIMEOUT {
            break;
        }
    }

    let mut exit_code: u32 = 0;
    // SAFETY: handle 有效且已收到退出信号。
    let got_code = unsafe { GetExitCodeProcess(launched.raw(), &mut exit_code) };
    if got_code == 0 {
        return Err(crate::AppError::InstallNeedsVerification);
    }
    Ok(std::process::ExitStatus::from_raw(exit_code))
}

/// What to do after one `msiexec` run.
#[cfg(any(test, windows))]
#[derive(Debug, PartialEq, Eq)]
enum MsiStep {
    Done,
    /// Silent install failed for another reason (elevation, required dialog
    /// input): show the package's own wizard, which may prompt for UAC.
    Interactive,
}

#[cfg(any(test, windows))]
fn msi_step(code: Option<i32>, silent: bool) -> crate::AppResult<MsiStep> {
    match code {
        Some(0) => Ok(MsiStep::Done),
        Some(code @ (1641 | 3010)) => Err(crate::AppError::RestartRequired(code)),
        Some(1602 | 1223) => Err(crate::AppError::cancelled("已取消 MSI 安装")),
        _ if silent => Ok(MsiStep::Interactive),
        Some(code) => Err(format!("MSI 安装未能成功完成 (退出代码: {code})").into()),
        None => Err(crate::AppError::InstallNeedsVerification),
    }
}

#[test]
fn msi_silent_failure_falls_back_to_the_wizard_once() {
    assert_eq!(msi_step(Some(0), true).unwrap(), MsiStep::Done);
    for code in [1641, 3010] {
        for silent in [true, false] {
            assert!(matches!(
                msi_step(Some(code), silent),
                Err(crate::AppError::RestartRequired(c)) if c == code
            ));
        }
    }
    for silent in [true, false] {
        assert!(msi_step(Some(1602), silent).unwrap_err().is_cancelled());
    }
    for code in [Some(1603), Some(1625), Some(5), None] {
        assert_eq!(msi_step(code, true).unwrap(), MsiStep::Interactive);
    }
    assert!(msi_step(Some(1603), false)
        .unwrap_err()
        .to_string()
        .contains("1603"));
}

/// Exit codes of a process that has run. Known cancellation codes end the
/// attempt cleanly; any other exit is left to the caller.
#[cfg(any(test, windows))]
fn postlaunch(code: Option<i32>, wizard_cancelled: bool) -> crate::AppResult<()> {
    match code {
        Some(n @ (1641 | 3010)) => Err(crate::AppError::RestartRequired(n)),
        Some(1602 | 1223) => Err(crate::AppError::cancelled("已取消安装")),
        _ if wizard_cancelled => Err(crate::AppError::cancelled("已取消安装")),
        None => Err(crate::AppError::InstallNeedsVerification),
        _ => Ok(()),
    }
}

#[test]
fn installer_cancellation_is_a_clean_cancel_not_a_pending_install() {
    for code in [Some(1602), Some(1223)] {
        assert!(postlaunch(code, false).unwrap_err().is_cancelled());
    }
    assert!(postlaunch(Some(2), true).unwrap_err().is_cancelled());
    assert!(matches!(
        postlaunch(None, false),
        Err(crate::AppError::InstallNeedsVerification)
    ));
    assert!(matches!(
        postlaunch(Some(3010), false),
        Err(crate::AppError::RestartRequired(3010))
    ));
    assert!(postlaunch(Some(0), false).is_ok());
    assert!(postlaunch(Some(1603), false).is_ok());
}

/// Windows MSI 安装体：先静默安装，失败时再交给安装包自身的向导（可弹出 UAC）。
#[cfg(target_os = "windows")]
pub async fn install_msi(installer_path: &Path, _app_id: &str) -> crate::AppResult<InstallOutcome> {
    use std::time::Duration;
    let msiexec = system_dir()?.join("msiexec.exe");
    let silent_status = tokio::process::Command::new(&msiexec)
        .env("MSIFASTINSTALL", "7")
        .arg("/i")
        .arg(installer_path)
        .arg("/qn")
        .arg("/norestart")
        .status()
        .await
        .map_err(|e| format!("调起 MSI 静默安装器失败: {}", e))?;
    if msi_step(silent_status.code(), true)? == MsiStep::Done {
        tokio::time::sleep(Duration::from_millis(800)).await;
        return Ok(InstallOutcome::Installed("MSI 静默安装已完成".to_string()));
    }
    log::info!(
        target: "installer",
        "MSI silent install exited with {:?}; opening the installer wizard",
        silent_status.code()
    );
    let wizard = tokio::process::Command::new(&msiexec)
        .arg("/i")
        .arg(installer_path)
        .arg("/norestart")
        .status()
        .await
        .map_err(|e| format!("调起 MSI 安装向导失败: {}", e))?;
    msi_step(wizard.code(), false)?;
    tokio::time::sleep(Duration::from_millis(800)).await;
    Ok(InstallOutcome::Installed("MSI 安装已完成".to_string()))
}

#[cfg(any(test, windows))]
fn setup_cancelled(kind: crate::installer::pe_sniff::SetupKind, code: i32) -> bool {
    use crate::installer::pe_sniff::SetupKind;
    code == 1602
        || matches!(
            (kind, code),
            (SetupKind::Inno, 2 | 5) | (SetupKind::Nsis, 1)
        )
}

#[test]
fn setup_cancellation_depends_on_the_installer_engine() {
    use crate::installer::pe_sniff::SetupKind::*;
    for kind in [Inno, Nsis, Unknown] {
        assert!(setup_cancelled(kind, 1602));
        assert_eq!(setup_cancelled(kind, 1), kind == Nsis);
        assert_eq!(setup_cancelled(kind, 2), kind == Inno);
        assert_eq!(setup_cancelled(kind, 5), kind == Inno);
    }
}

/// Windows SetupExe 安装体。
#[cfg(target_os = "windows")]
pub async fn install_setup_exe(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    use std::time::Duration;
    let source = installer_path.to_owned();
    let setup_kind =
        crate::installer::run_blocking(move || sniff_setup_kind_from_file(&source)).await?;
    let silent_args = silent_args_for_setup_kind(&setup_kind);
    let status = match tokio::process::Command::new(installer_path)
        .args(&silent_args)
        .spawn()
    {
        Ok(mut child) => child
            .wait()
            .await
            .map_err(|_| crate::AppError::InstallNeedsVerification)?,
        // ERROR_ELEVATION_REQUIRED: CreateProcess did not start the installer.
        // Let Windows present UAC through the registered shell verb.
        Err(e) if e.raw_os_error() == Some(740) => {
            let params = setup_handoff_parameters(e.raw_os_error(), &silent_args)
                .ok_or("无法安全保留原安装参数，请手动打开安装程序")?;
            shell_execute_wait(
                &installer_path.to_string_lossy(),
                "runas",
                &params,
                "安装向导",
            )
            .await?
        }
        Err(e) if e.raw_os_error() == Some(1223) => {
            return Err(crate::AppError::AuthorizationCancelled)
        }
        Err(e) => return Err(format!("调起安装程序失败: {e}").into()),
    };

    tokio::time::sleep(Duration::from_millis(800)).await;

    if status.success() {
        Ok(InstallOutcome::Installed("安装程序已完成".to_string()))
    } else {
        let code = status.code().unwrap_or(-1);
        postlaunch(status.code(), setup_cancelled(setup_kind, code))?;
        Err(format!("安装程序未能成功完成 (退出代码: {})", code).into())
    }
}

/// Hand an MSIX/AppX package to the system App Installer. Packaged
/// activation usually returns no process to wait on; the caller then checks
/// the registration like any other installer result.
#[cfg(target_os = "windows")]
pub async fn open_app_package(package: &Path) -> crate::AppResult<()> {
    match shell_execute_wait(
        &package.to_string_lossy(),
        "open",
        "",
        "Windows 应用安装程序",
    )
    .await
    {
        Ok(status) => postlaunch(status.code(), false),
        Err(crate::AppError::InstallNeedsVerification) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Opens Settings > Apps > Installed apps, where Windows removes app packages.
#[cfg(target_os = "windows")]
pub fn open_installed_apps_settings() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:appsfeatures")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开 Windows 应用设置：{e}"))
}

/// Default executable handoff never treats a system app package as a Setup EXE.
#[cfg(target_os = "windows")]
pub async fn install_fallback_default(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    if crate::installer::capabilities::is_windows_app_package(installer_path) {
        return Err(crate::installer::capabilities::WINDOWS_APP_INSTALLER_REQUIRED.into());
    }
    let status = tokio::process::Command::new(installer_path)
        .status()
        .await
        .map_err(|e| format!("调起安装程序失败 ({}): {}", installer_path.display(), e))?;
    if status.success() {
        Ok(InstallOutcome::Installed("安装程序已处理完成".to_string()))
    } else {
        Err("处理未正常完成".into())
    }
}

#[cfg(all(test, target_os = "windows"))]
mod fallback_tests {
    use super::*;

    #[tokio::test]
    async fn fallback_surfaces_spawn_error_for_missing_installer() {
        let missing = std::env::temp_dir().join(format!("yezi-missing-{}.exe", std::process::id()));
        assert!(install_fallback_default(&missing).await.is_err());
    }

    #[tokio::test]
    async fn fallback_leaves_windows_app_package_to_manual_system_installation() {
        let dir = tempfile::tempdir().unwrap();
        let asset = dir.path().join("Example.msixbundle");
        std::fs::write(&asset, b"not installed").unwrap();
        let error = install_fallback_default(&asset).await.unwrap_err();
        assert_eq!(
            error.to_string(),
            crate::installer::capabilities::WINDOWS_APP_INSTALLER_REQUIRED
        );
    }
}

#[cfg(any(test, windows))]
pub(in crate::installer) fn uninstall_result(
    code: Result<u32, u32>,
    finished: bool,
    present: bool,
) -> Result<bool, String> {
    match code {
        // UAC declined before anything ran.
        Err(1223) => Ok(false),
        Err(error) => Err(format!("无法启动官方卸载程序（Windows 错误 {error}）")),
        Ok(_) if !finished => Err("卸载子进程仍在运行，结果待核对".into()),
        // The wizard was cancelled or elevation was declined inside it.
        Ok(1602 | 1223) => Ok(false),
        // Removal ran; the caller confirms that the program or its
        // registration is gone (some uninstallers finish asynchronously).
        Ok(0 | 1641 | 3010) => Ok(true),
        Ok(status) if present => Err(format!(
            "卸载程序异常退出（退出代码 {status}），应用仍在。可重新检查，或选择「从列表移除」"
        )),
        Ok(_) => Ok(true),
    }
}

#[cfg(windows)]
pub(in crate::installer) fn system_dir() -> Result<std::path::PathBuf, String> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut result = [0u16; 32768];
    // SAFETY: result is writable for the supplied count in UTF-16 units.
    let n = unsafe { GetSystemDirectoryW(result.as_mut_ptr(), result.len() as u32) } as usize;
    if n == 0 || n >= result.len() {
        return Err("无法确认系统目录".into());
    }
    Ok(String::from_utf16(&result[..n])
        .map_err(|e| e.to_string())?
        .into())
}

/// Supply a private job *at creation*, not after spawn. An early-exiting
/// bootstrapper cannot launch an untracked child in the intervening window.
#[cfg(windows)]
pub(in crate::installer) fn uninstall(
    exe: &str,
    args: &[String],
    main: &Path,
    pins: Vec<std::fs::File>,
    started: &mut bool,
) -> Result<bool, String> {
    use std::{
        io,
        mem::{size_of, zeroed},
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::{
        Foundation::{GetLastError, HANDLE, WAIT_OBJECT_0},
        System::{
            JobObjects::{
                CreateJobObjectW, JobObjectBasicAccountingInformation, QueryInformationJobObject,
                JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            },
            Threading::{
                CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
                InitializeProcThreadAttributeList, UpdateProcThreadAttribute, WaitForSingleObject,
                EXTENDED_STARTUPINFO_PRESENT, INFINITE, PROCESS_INFORMATION,
                PROC_THREAD_ATTRIBUTE_JOB_LIST, STARTUPINFOEXW,
            },
        },
    };
    if !Path::new(exe).is_absolute()
        || exe.contains(['"', '\0'])
        || args.iter().any(|s| s.contains(['"', '\0']))
    {
        return Err("卸载参数不安全".into());
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let program = wide(exe);
    let mut command = format!("\"{exe}\"");
    for arg in args {
        command.push_str(" \"");
        command.push_str(arg);
        command.push_str(&"\\".repeat(arg.len() - arg.trim_end_matches('\\').len()));
        command.push('"');
    }
    let mut command = wide(&command);
    let error = || io::Error::last_os_error().to_string();
    // SAFETY: unnamed job without inherited handles or kill-on-close.
    let job = OwnedProcessHandle(unsafe { CreateJobObjectW(null(), null()) });
    if job.raw().is_null() {
        return Err(error());
    }
    // SAFETY: first call obtains required byte size. The backing allocation is
    // pointer-aligned; both it and the job handle live through CreateProcessW.
    let mut bytes = 0usize;
    unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
    if bytes == 0 {
        return Err(error());
    }
    let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let list = storage.as_mut_ptr().cast();
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    let mut process: PROCESS_INFORMATION = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = list;
    let launched = unsafe {
        if InitializeProcThreadAttributeList(list, 1, 0, &mut bytes) == 0 {
            return Err(error());
        }
        let status = if UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            std::ptr::addr_of!(job.0).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ) == 0
            || CreateProcessW(
                program.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT,
                null(),
                null(),
                &startup.StartupInfo,
                &mut process,
            ) == 0
        {
            Err(GetLastError())
        } else {
            Ok(())
        };
        DeleteProcThreadAttributeList(list);
        status
    };
    drop(pins);
    if let Err(error) = launched {
        return uninstall_result(Err(error), true, true);
    }
    *started = true;
    let parent = OwnedProcessHandle(process.hProcess);
    drop(OwnedProcessHandle(process.hThread));
    let mut status = 0;
    // SAFETY: parent and job remain live and output structures are correctly sized.
    unsafe {
        if WaitForSingleObject(parent.raw(), INFINITE) != WAIT_OBJECT_0
            || GetExitCodeProcess(parent.raw(), &mut status) == 0
        {
            return Err(format!("卸载进程状态待核对：{}", error()));
        }
        loop {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            if QueryInformationJobObject(
                job.raw(),
                JobObjectBasicAccountingInformation,
                std::ptr::addr_of_mut!(info).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            ) == 0
            {
                return Err(format!("子进程状态待核对：{}", error()));
            }
            if info.ActiveProcesses == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    let present = match std::fs::symlink_metadata(main) {
        Ok(_) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(format!("无法确认卸载结果：{e}")),
    };
    uninstall_result(Ok(status), true, present)
}

#[cfg(any(windows, test))]
pub(in crate::installer) fn msi_product(args: &[String]) -> Option<&str> {
    let product = match args {
        [arg] if arg.get(..2)?.eq_ignore_ascii_case("/x") => &arg[2..],
        [action, code] if action.eq_ignore_ascii_case("/x") => code.as_str(),
        _ => return None,
    };
    let code = product.strip_prefix('{')?.strip_suffix('}')?;
    (code.len() == 36
        && code.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        }))
    .then_some(product)
}

#[test]
fn only_an_explicit_msi_uninstall_for_a_single_product_is_eligible() {
    let guid = "{43267239-105f-4021-9006-273ac8272000}";
    assert_eq!(msi_product(&[format!("/X{guid}")]), Some(guid));
    assert_eq!(msi_product(&["/x".into(), guid.into()]), Some(guid));
    for args in [
        vec![format!("/I{guid}")],
        vec!["/X{invalid}".into()],
        vec![format!("/X{guid}"), "/q".into()],
    ] {
        assert!(msi_product(&args).is_none())
    }
}

#[cfg(test)]
mod uninstall_tests {
    use super::*;
    #[test]
    fn cancellation_is_not_failure_and_a_clean_exit_is_success() {
        assert_eq!(uninstall_result(Err(1223), true, true), Ok(false));
        for status in [1602, 1223] {
            assert_eq!(uninstall_result(Ok(status), true, true), Ok(false));
            assert_eq!(uninstall_result(Ok(status), true, false), Ok(false));
        }
        assert!(uninstall_result(Err(5), true, false).is_err());
        assert!(uninstall_result(Ok(1603), true, true)
            .unwrap_err()
            .contains("1603"));
        // A failing exit code with the program gone is still a removal.
        assert_eq!(uninstall_result(Ok(1603), true, false), Ok(true));
        for status in [0, 1641, 3010] {
            assert_eq!(uninstall_result(Ok(status), true, true), Ok(true));
        }
        assert!(uninstall_result(Ok(0), false, false).is_err());
    }
}
