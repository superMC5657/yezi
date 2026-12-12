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
            // SAFETY: 句柄由 ShellExecuteExW 返回且仅在此处关闭一次。
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

/// 以 ShellExecuteExW("open") 调起 `.msix` / `.msixbundle` / `.lnk` 等系统外壳目标并等待进程退出。
#[cfg(target_os = "windows")]
pub(crate) async fn shell_execute_open_wait(
    file: &str,
    action_label: &str,
) -> Result<std::process::ExitStatus, String> {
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
        let verb_w = to_wide("open");
        // SAFETY: 全零值对 SHELLEXECUTEINFOW 合法（指针字段为 null）。
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb_w.as_ptr();
        info.lpFile = file_w.as_ptr();
        info.nShow = 1; // SW_SHOWNORMAL

        // SAFETY: info 已初始化，宽字符串缓冲存活到本次调用结束。
        if unsafe { ShellExecuteExW(&mut info) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!(
                "调起{}失败 (Windows 错误码 {}): {}",
                action_label, err, file
            ));
        }
        Arc::new(OwnedProcessHandle(info.hProcess))
    };

    if launched.raw().is_null() {
        return Ok(std::process::ExitStatus::from_raw(0));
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
        .map_err(|e| format!("等待{}进程失败: {}", action_label, e))?;
        if wa == WAIT_FAILED {
            return Err(format!(
                "等待{}进程失败 (Windows 错误码 {})",
                action_label, err
            ));
        }
        if wa != WAIT_TIMEOUT {
            break;
        }
    }

    let mut exit_code: u32 = 0;
    // SAFETY: handle 有效且已收到退出信号。
    let got_code = unsafe { GetExitCodeProcess(launched.raw(), &mut exit_code) };
    if got_code == 0 {
        return Err(format!("获取{}进程退出码失败", action_label));
    }
    Ok(std::process::ExitStatus::from_raw(exit_code))
}

/// Windows MSI 安装体。
#[cfg(target_os = "windows")]
pub async fn install_msi(installer_path: &Path, app_id: &str) -> crate::AppResult<InstallOutcome> {
    use std::time::Duration;
    let silent_status = tokio::process::Command::new("msiexec.exe")
        .env("MSIFASTINSTALL", "7")
        .arg("/i")
        .arg(installer_path)
        .arg("/qn")
        .arg("/norestart")
        .status()
        .await
        .map_err(|e| format!("调起 MSI 静默安装器失败: {}", e))?;

    if silent_status.success() {
        tokio::time::sleep(Duration::from_millis(800)).await;
        return Ok(InstallOutcome::Installed("MSI 静默安装已完成".to_string()));
    }

    let code = silent_status.code().unwrap_or(-1);
    if code == 1602 {
        return Err(crate::AppError::cancelled("用户取消了 MSI 安装向导"));
    }

    let mut ev = yezi_net::z_log::WideEvent::new("installer", "msi silent fallback");
    ev.field("id", app_id)
        .field("code", code)
        .dev("mode", "interactive_wizard");
    ev.warn();

    let mut fallback = tokio::process::Command::new("msiexec.exe")
        .env("MSIFASTINSTALL", "7")
        .arg("/i")
        .arg(installer_path)
        .spawn()
        .map_err(|e| format!("静默安装被拒绝且拉起 MSI 向导失败: {}", e))?;

    let fallback_status = fallback
        .wait()
        .await
        .map_err(|e| format!("MSI 向导进程异常: {}", e))?;

    if fallback_status.success() {
        tokio::time::sleep(Duration::from_millis(800)).await;
        Ok(InstallOutcome::Installed("MSI 安装已完成".to_string()))
    } else {
        let fb_code = fallback_status.code().unwrap_or(-1);
        if fb_code == 1602 {
            Err(crate::AppError::cancelled("用户取消了 MSI 安装向导"))
        } else {
            Err(format!("MSI 安装未能成功完成 (退出代码: {})", fb_code).into())
        }
    }
}

/// Windows SetupExe 安装体。
#[cfg(target_os = "windows")]
pub async fn install_setup_exe(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    use std::time::Duration;
    let setup_kind = sniff_setup_kind_from_file(installer_path);
    let silent_args = silent_args_for_setup_kind(&setup_kind);
    let mut child = tokio::process::Command::new(installer_path)
        .args(&silent_args)
        .spawn()
        .map_err(|e| format!("调起安装程序失败: {}", e))?;

    let status = child
        .wait()
        .await
        .map_err(|e| format!("安装程序运行异常: {}", e))?;

    tokio::time::sleep(Duration::from_millis(800)).await;

    if status.success() {
        Ok(InstallOutcome::Installed("安装程序已完成".to_string()))
    } else {
        let code = status.code().unwrap_or(-1);
        if code == 1602 || code == 1 || code == 2 {
            Err(crate::AppError::cancelled(format!(
                "用户取消了安装向导或安装已中止 (退出代码: {})",
                code
            )))
        } else {
            Err(format!("安装程序未能成功完成 (退出代码: {})", code).into())
        }
    }
}

/// Windows MSIX / MSIXBundle 安装体（经 `ShellExecuteExW("open")` 调起系统 App Installer）。
#[cfg(target_os = "windows")]
pub async fn install_msix(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    if !installer_path.is_file() {
        return Err(format!("MSIX 安装包不存在: {}", installer_path.display()).into());
    }
    let ext = installer_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "msix" && ext != "msixbundle" {
        return Err(format!("非法的 MSIX 安装包扩展名: {}", installer_path.display()).into());
    }
    let status =
        shell_execute_open_wait(&installer_path.to_string_lossy(), "MSIX 安装程序").await?;
    if status.success() {
        Ok(InstallOutcome::Installed("MSIX 安装已完成".to_string()))
    } else {
        let code = status.code().unwrap_or(-1);
        if code == 1602 || code == 1 || code == 2 {
            Err(crate::AppError::cancelled(format!(
                "用户取消了 MSIX 安装或安装已中止 (退出代码: {})",
                code
            )))
        } else {
            Err(format!("MSIX 安装未能成功完成 (退出代码: {})", code).into())
        }
    }
}

/// 直接以资产路径拉起安装进程（`.msix`/`.msixbundle` 自动转交 `install_msix`）。
#[cfg(target_os = "windows")]
pub async fn install_fallback_default(installer_path: &Path) -> crate::AppResult<InstallOutcome> {
    let lower = installer_path.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".msix") || lower.ends_with(".msixbundle") {
        return install_msix(installer_path).await;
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
    async fn install_msix_rejects_missing_and_wrong_extension() {
        let missing = std::env::temp_dir().join("yezi-missing.msix");
        assert!(install_msix(&missing).await.is_err());

        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("not-msix.exe");
        std::fs::write(&bad, b"MZ").unwrap();
        assert!(install_msix(&bad).await.is_err());
    }
}
