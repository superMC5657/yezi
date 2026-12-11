pub mod linux;
pub mod macos;
pub mod windows;

use std::path::Path;

/// 安装执行结果：平台跳过是全量 no-op，必须是结构化的非成功信号，
/// 调用方将其映射为"未安装"（绝不落库为已安装），保持文案人类可读。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed(String),
    Skipped(String),
}

impl InstallOutcome {
    /// `Installed` ⇒ `Ok`；`Skipped` ⇒ `Err`（非成功，调用方 `?` 直接中断、不落库）。
    pub fn into_result(self) -> Result<String, String> {
        match self {
            InstallOutcome::Installed(msg) => Ok(msg),
            InstallOutcome::Skipped(msg) => Err(msg),
        }
    }
}

/// 判断是否属于用户主动取消安装流程（SSOT，卸载侧同步复用）。
pub(crate) fn is_user_cancellation(reason: &str) -> bool {
    reason.contains("用户取消")
        || reason.contains("被取消")
        || reason.contains("安装已中止")
        || reason.contains("cancelled")
        || reason.contains("canceled")
        || reason.contains("1602")
}

/// argv 统一执行入口：deb/rpm/pkg/dmg 共用，防空 argv 索引越界 panic。
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn run_argv(argv: &[String]) -> Result<std::process::ExitStatus, String> {
    let (prog, args) = argv
        .split_first()
        .ok_or_else(|| "空 argv：拒绝执行".to_string())?;
    tokio::process::Command::new(prog)
        .args(args)
        .status()
        .await
        .map_err(|e| e.to_string())
}

/// 外部安装器更新后置核验：若更新前与更新后从权威静态源读到的版本号仍一致且严格低于目标版本，
/// 说明外部向导可能被静默取消或未完成实际升级，禁止写入虚假新版本。
pub fn verify_external_installer_upgrade(
    before_static_ver: Option<&str>,
    after_static_ver: Option<&str>,
    target_release_ver: &str,
) -> Result<(), String> {
    let Some(before) = before_static_ver.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    let Some(after) = after_static_ver.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if crate::scanner::version::same_version(before, after)
        && crate::installer::managed::is_version_newer(after, target_release_ver)
    {
        return Err(format!(
            "外部安装程序已退出，但系统检测到的本地版本仍停留在 {}（未升级至 {}），可能已被取消或未完成升级",
            after, target_release_ver
        ));
    }
    Ok(())
}

/// 外部安装器完成后的路径解析：嗅探结果非空时优先采纳，否则若原有安装路径仍存在于磁盘则予以保留，
/// 避免嗅探瞬时失败冲掉有效 `install_path`。
pub fn resolve_post_installer_path(probed: Option<String>, existing: Option<&Path>) -> String {
    if let Some(p) = probed {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(prev) = existing {
        if !prev.as_os_str().is_empty() && prev.exists() {
            return prev.to_string_lossy().into_owned();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_external_installer_upgrade_checks_static_version_progress() {
        // 静态版本未变且低于目标版本 -> 报错防假成功
        let err =
            verify_external_installer_upgrade(Some("1.0.0"), Some("1.0.0"), "2.0.0").unwrap_err();
        assert!(err.contains("1.0.0") && err.contains("2.0.0"));

        // 成功升级 -> 放行
        assert!(verify_external_installer_upgrade(Some("1.0.0"), Some("2.0.0"), "2.0.0").is_ok());

        // 无静态版本（前或后缺失） -> 放行，避免误杀无法静态读版本的软件
        assert!(verify_external_installer_upgrade(None, Some("1.0.0"), "2.0.0").is_ok());
        assert!(verify_external_installer_upgrade(Some("1.0.0"), None, "2.0.0").is_ok());

        // 已经是最新或更高版本 -> 放行
        assert!(verify_external_installer_upgrade(Some("2.0.0"), Some("2.0.0"), "2.0.0").is_ok());
    }

    #[test]
    fn resolve_post_installer_path_preserves_existing_when_probing_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let existing_exe = dir.path().join("app.exe");
        std::fs::write(&existing_exe, b"exe").unwrap();

        assert_eq!(
            resolve_post_installer_path(None, Some(&existing_exe)),
            existing_exe.to_string_lossy()
        );
        assert_eq!(
            resolve_post_installer_path(Some("  ".to_string()), Some(&existing_exe)),
            existing_exe.to_string_lossy()
        );
        assert_eq!(
            resolve_post_installer_path(Some(r"C:\New\App.exe".to_string()), Some(&existing_exe)),
            r"C:\New\App.exe"
        );
        let missing = dir.path().join("missing.exe");
        assert_eq!(resolve_post_installer_path(None, Some(&missing)), "");
    }
}
