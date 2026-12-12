//! 用户自定义本地扫描目录（`custom_scan_dirs`）的纯数据类型、校验与归一化规则（零 IO / 零环境变量）。
//! 涉及宿主环境变量展开与磁盘 `is_dir()` 探测的入口由 `yezi-scanner::scan_dirs` 提供。

pub const MAX_CUSTOM_SCAN_DIRS: usize = 20;

pub fn is_drive_or_root_path(path_str: &str) -> bool {
    let s = path_str.trim();
    if s == "/" || s == "\\" {
        return true;
    }
    let stripped = s
        .strip_prefix(r"\\?\")
        .or_else(|| s.strip_prefix("//?/"))
        .unwrap_or(s);
    let bytes = stripped.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &stripped[2..];
        return rest.is_empty() || rest.chars().all(|c| c == '\\' || c == '/');
    }
    false
}

/// 纯函数判断路径是否指向受保护的系统目录；调用方可传入已读取的 `WINDIR` 值做动态匹配。
pub fn is_protected_system_scan_dir_with_windir(path_str: &str, windir: Option<&str>) -> bool {
    let trimmed = path_str.trim();
    let lower_raw = trimmed.to_ascii_lowercase();
    if lower_raw == "%windir%"
        || lower_raw.starts_with("%windir%\\")
        || lower_raw.starts_with("%windir%/")
        || lower_raw == "%systemroot%"
        || lower_raw.starts_with("%systemroot%\\")
        || lower_raw.starts_with("%systemroot%/")
    {
        return true;
    }

    let win = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();

    // Windows 保护目录：<drive>:\windows（含子目录）与 <drive>:\programdata\microsoft（含子目录）
    if let Some(after_drive) = win.get(2..) {
        if win.as_bytes().get(1) == Some(&b':')
            && (after_drive == "\\windows"
                || after_drive.starts_with("\\windows\\")
                || after_drive == "\\programdata\\microsoft"
                || after_drive.starts_with("\\programdata\\microsoft\\"))
        {
            return true;
        }
    }
    if let Some(windir) = windir {
        let wd = windir
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
        if !wd.is_empty() && (win == wd || win.starts_with(&format!("{wd}\\"))) {
            return true;
        }
    }

    // Unix 保护目录：/、/bin、/sbin、/usr、/etc、/var、/System、/Library
    let unix_raw = trimmed.replace('\\', "/");
    let unix_trimmed = unix_raw.trim_end_matches('/');
    let unix_norm = if unix_trimmed.is_empty() {
        "/"
    } else {
        unix_trimmed
    };
    let unix_lower = unix_norm.to_ascii_lowercase();
    if matches!(
        unix_lower.as_str(),
        "/" | "/bin" | "/sbin" | "/usr" | "/etc" | "/var" | "/system" | "/library"
    ) {
        return true;
    }
    for prefix in ["/bin/", "/sbin/", "/etc/", "/system/"] {
        if unix_lower.starts_with(prefix) {
            return true;
        }
    }
    false
}

fn normalize_stored_scan_dir(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed == "~" || trimmed == "/" {
        return trimmed.to_string();
    }
    let stripped = trimmed.trim_end_matches(['/', '\\']);
    if stripped.is_empty() {
        trimmed.to_string()
    } else {
        stripped.to_string()
    }
}

fn scan_dir_dedup_key(normalized: &str) -> String {
    let is_windows_like = cfg!(target_os = "windows")
        || (normalized.len() >= 2
            && normalized.as_bytes()[0].is_ascii_alphabetic()
            && normalized.as_bytes()[1] == b':')
        || normalized.contains('\\');
    if is_windows_like {
        normalized
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    } else {
        normalized.trim_end_matches('/').to_string()
    }
}

/// 校验并归一化自定义本地扫描目录列表：由调用方注入环境展开器与可选 `WINDIR`，
/// 拒绝空串、控制字符、UNC 网络路径、盘符根与系统关键目录，去重并限制 20 条。
pub fn validate_and_normalize_with(
    dirs: &[String],
    expand: impl Fn(&str) -> String,
    windir: Option<&str>,
) -> Result<Vec<String>, String> {
    if dirs.len() > MAX_CUSTOM_SCAN_DIRS {
        return Err(format!(
            "自定义扫描路径最多支持 {} 个目录",
            MAX_CUSTOM_SCAN_DIRS
        ));
    }
    let mut out: Vec<String> = Vec::with_capacity(dirs.len());
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for raw in dirs {
        if raw.chars().any(char::is_control) {
            return Err("自定义扫描路径不得包含控制字符".to_string());
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("自定义扫描路径不能为空".to_string());
        }
        if crate::path_utils::is_windows_network_path(trimmed)
            || trimmed.starts_with("//")
            || trimmed.starts_with("\\\\")
        {
            return Err(format!("不支持网络共享路径 (UNC): {}", trimmed));
        }

        let expanded = expand(trimmed);
        if is_drive_or_root_path(trimmed) || is_drive_or_root_path(&expanded) {
            return Err(format!("不允许添加磁盘或文件系统根目录: {}", trimmed));
        }
        if is_protected_system_scan_dir_with_windir(trimmed, windir)
            || is_protected_system_scan_dir_with_windir(&expanded, windir)
        {
            return Err(format!("不允许添加系统关键目录: {}", trimmed));
        }

        let normalized = normalize_stored_scan_dir(trimmed);
        let key = scan_dir_dedup_key(&normalized);
        if seen.insert(key) {
            out.push(normalized);
        }
    }
    Ok(out)
}

/// 纯静态规则校验与归一化（不读取环境变量，供 `yezi-db` 等全平台无桌面层使用）。
pub fn validate_and_normalize_pure(dirs: &[String]) -> Result<Vec<String>, String> {
    validate_and_normalize_with(dirs, str::to_string, None)
}

/// 解析并按纯静态规则校验 `custom_scan_dirs` JSON 字符串数组。
pub fn parse_and_validate_json(value: &str) -> Result<Vec<String>, String> {
    if value.chars().any(char::is_control) {
        return Err("custom_scan_dirs 不得包含控制字符".to_string());
    }
    let dirs: Vec<String> = serde_json::from_str(value)
        .map_err(|e| format!("custom_scan_dirs 必须是 JSON 字符串数组: {}", e))?;
    validate_and_normalize_pure(&dirs)
}

/// 前端展示用的目录条目：失效目录（`exists: false`）扫描时静默跳过。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomScanDirEntry {
    pub path: String,
    pub exists: bool,
}

/// 解析已落库的设置值；缺失或损坏时视为空列表。
pub fn parse_stored(raw: Option<&str>) -> Vec<String> {
    raw.and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn pure_scan_dirs_validation_rejects_unsafe_paths_and_deduplicates() {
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
                super::validate_and_normalize_pure(&[bad.to_string()]).is_err(),
                "{bad:?} must be rejected"
            );
        }

        let too_many: Vec<String> = (0..21).map(|i| format!(r"D:\Portable\App{i}")).collect();
        assert!(super::validate_and_normalize_pure(&too_many).is_err());

        let ok = super::validate_and_normalize_pure(&[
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
