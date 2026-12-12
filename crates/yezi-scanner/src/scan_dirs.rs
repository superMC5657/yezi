//! 桌面端自定义本地扫描目录（`custom_scan_dirs`）的环境变量展开、系统目录校验与磁盘存在性探测。

use std::path::PathBuf;

pub use yezi_model::scan_dirs::{
    is_drive_or_root_path, parse_stored, CustomScanDirEntry, MAX_CUSTOM_SCAN_DIRS,
};

fn expand_custom_scan_env_for_check(raw: &str) -> String {
    let base = crate::paths::expand_env_path(raw)
        .to_string_lossy()
        .to_string();
    let mut out = base;
    for var in ["WINDIR", "SystemRoot", "ProgramData"] {
        let token = format!("%{var}%");
        if let Some(pos) = out.to_ascii_lowercase().find(&token.to_ascii_lowercase()) {
            if let Ok(val) = std::env::var(var) {
                let mut replaced = String::with_capacity(out.len() + val.len());
                replaced.push_str(&out[..pos]);
                replaced.push_str(&val);
                replaced.push_str(&out[pos + token.len()..]);
                out = replaced;
            }
        }
    }
    out
}

pub fn is_protected_system_scan_dir(path_str: &str) -> bool {
    let windir = std::env::var("WINDIR").ok();
    yezi_model::scan_dirs::is_protected_system_scan_dir_with_windir(path_str, windir.as_deref())
}

/// 校验并归一化自定义本地扫描目录列表：先展开宿主环境变量，再拒绝空串、控制字符、UNC 网络路径、
/// 盘符根与系统关键目录，去重并限制 20 条。
pub fn validate_and_normalize(dirs: &[String]) -> Result<Vec<String>, String> {
    let windir = std::env::var("WINDIR").ok();
    yezi_model::scan_dirs::validate_and_normalize_with(
        dirs,
        expand_custom_scan_env_for_check,
        windir.as_deref(),
    )
}

pub fn parse_and_validate_json(value: &str) -> Result<Vec<String>, String> {
    if value.chars().any(char::is_control) {
        return Err("custom_scan_dirs 不得包含控制字符".to_string());
    }
    let dirs: Vec<String> = serde_json::from_str(value)
        .map_err(|e| format!("custom_scan_dirs 必须是 JSON 字符串数组: {}", e))?;
    validate_and_normalize(&dirs)
}

pub fn entries_with_existence(dirs: &[String]) -> Vec<CustomScanDirEntry> {
    dirs.iter()
        .map(|p| CustomScanDirEntry {
            path: p.clone(),
            exists: crate::paths::expand_env_path(p).is_dir(),
        })
        .collect()
}

/// 展开环境变量并只保留当前存在的目录，作为本轮扫描输入。
pub fn existing_scan_roots(dirs: &[String]) -> Vec<PathBuf> {
    dirs.iter()
        .map(|s| crate::paths::expand_env_path(s))
        .filter(|p| p.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn custom_scan_dirs_validation_rejects_unsafe_paths_and_deduplicates() {
        for bad in [
            r"C:\",
            "D:",
            "/",
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\ProgramData\Microsoft\Windows",
            "%WINDIR%",
            "/usr",
            "/bin",
            "/etc",
            "/System",
            "/Library",
            r"\\attacker\share",
            "//attacker/share",
            "",
            "   ",
            "D:\\Apps\u{0}Evil",
        ] {
            assert!(
                super::validate_and_normalize(&[bad.to_string()]).is_err(),
                "{bad:?} must be rejected"
            );
        }

        let too_many: Vec<String> = (0..21).map(|i| format!(r"D:\Portable\App{i}")).collect();
        assert!(super::validate_and_normalize(&too_many).is_err());

        let ok = super::validate_and_normalize(&[
            r" D:\PortableApps\ ".to_string(),
            r"d:/PortableApps".to_string(),
            r"~/bin/".to_string(),
        ])
        .expect("valid paths should normalize and deduplicate");
        assert_eq!(
            ok,
            vec![r"D:\PortableApps".to_string(), "~/bin".to_string()]
        );
    }
}
