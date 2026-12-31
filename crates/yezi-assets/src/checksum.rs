use super::rank::TargetHost;
use super::vocab::{contains_word, detect_arch, detect_explicit_os, DetectedArch, DetectedOs};

/// 判断小写文件名是否为可抓取的 SHA-256 校验清单候选：
/// 排除二进制安装包、压缩归档、签名与结构化元数据，防止误下 `sha256sum-win.exe` / `checksum-cli.zip` / `SHA256SUMS.asc`。
pub fn is_checksum_manifest_asset(lower_name: &str) -> bool {
    const NON_MANIFEST_SUFFIXES: &[&str] = &[
        ".exe",
        ".msi",
        ".msix",
        ".msixbundle",
        ".appx",
        ".appxbundle",
        ".dmg",
        ".pkg",
        ".appimage",
        ".deb",
        ".rpm",
        ".apk",
        ".ipa",
        ".zip",
        ".7z",
        ".rar",
        ".tar",
        ".gz",
        ".tgz",
        ".xz",
        ".txz",
        ".bz2",
        ".tbz2",
        ".zst",
        ".iso",
        ".bin",
        ".run",
        ".sh",
        ".bat",
        ".cmd",
        ".ps1",
        ".dll",
        ".so",
        ".dylib",
        ".sig",
        ".asc",
        ".gpg",
        ".minisig",
        ".pem",
        ".crt",
        ".cer",
        ".sbom",
        ".blockmap",
        ".zsync",
        ".json",
        ".yml",
        ".yaml",
        ".xml",
        ".md",
        ".spk",
        ".fpk",
        ".flatpak",
        ".pacman",
    ];
    if NON_MANIFEST_SUFFIXES
        .iter()
        .any(|suf| lower_name.ends_with(suf))
    {
        return false;
    }
    if (lower_name.contains("sha512") || lower_name.contains("sha1") || lower_name.contains("md5"))
        && !lower_name.contains("sha256")
    {
        return false;
    }
    lower_name.ends_with(".sha256")
        || lower_name.ends_with(".sha256sum")
        || lower_name.ends_with(".sha256sums")
        || lower_name.contains("checksum")
        || lower_name.contains("sha256")
}

fn checksum_asset_eligible_impl(
    lower_name: &str,
    host_os: Option<DetectedOs>,
    host_arch: Option<DetectedArch>,
    confirmed_guest: impl Fn(DetectedArch) -> bool,
) -> (bool, &'static str) {
    // A package name may contain ".app." without identifying a macOS bundle.
    let os_hint = if host_os == Some(DetectedOs::Android) && lower_name.contains(".apk.") {
        detect_explicit_os(lower_name).or(Some(DetectedOs::Android))
    } else {
        detect_checksum_os(lower_name)
    };
    let has_any_os = os_hint.is_some();
    if let (Some(os), Some(target_os)) = (os_hint, host_os) {
        if os != target_os {
            let reason = match os {
                DetectedOs::Linux => "linux",
                DetectedOs::MacOS => "macos",
                DetectedOs::Windows => "windows",
                _ => "other_os",
            };
            return (false, reason);
        }
    }

    // Android 详情可在同一进程里为多个设备 ABI 选包，清单不能只取进程架构。
    if host_os == Some(DetectedOs::Android) {
        return (
            true,
            if has_any_os {
                "platform_match"
            } else {
                "generic"
            },
        );
    }
    let arch_match = detect_arch(lower_name);
    let has_any_arch = arch_match.explicit && arch_match.arch != DetectedArch::Universal;
    if has_any_arch {
        let arch_ok = host_arch == Some(DetectedArch::Universal)
            || host_arch == Some(arch_match.arch)
            || confirmed_guest(arch_match.arch);
        if !arch_ok {
            let reason = match arch_match.arch {
                DetectedArch::Aarch64 => "arm64",
                DetectedArch::X86_64 => "x86_64",
                DetectedArch::X86 => "x86",
                _ => "other_arch",
            };
            return (false, reason);
        }
    }

    if has_any_os || has_any_arch {
        (true, "platform_match")
    } else {
        (true, "generic")
    }
}

/// 按强类型宿主 OS/Arch 判断 checksum 文件名是否与目标宿主相关（入参 `lower_name` 须为小写）。
pub fn checksum_asset_platform_eligible_for_host(
    lower_name: &str,
    host: TargetHost,
) -> (bool, &'static str) {
    let host_os = if host.os == DetectedOs::Unknown {
        None
    } else {
        Some(host.os)
    };
    checksum_asset_eligible_impl(lower_name, host_os, Some(host.arch), |arch| {
        host.supports_guest(arch)
    })
}

/// 按指定宿主 OS/Arch 字符串判断 checksum 文件名是否与目标宿主相关（入参 `lower_name` 须为小写）。
/// 无 OS/Arch 提示词的通用清单（如 `SHA256SUMS` / `checksums.txt`）在全平台放行；
/// 携带明确平台/架构词时按词边界精确匹配，复用 `vocab` 统一词表。
pub fn checksum_asset_platform_eligible_for(
    lower_name: &str,
    host_os: &str,
    host_arch: &str,
) -> (bool, &'static str) {
    let parsed_os = match DetectedOs::parse_exact(host_os) {
        Some(DetectedOs::Unknown) | None => None,
        Some(os) => Some(os),
    };
    let parsed_arch = DetectedArch::parse_alias(host_arch);
    checksum_asset_eligible_impl(lower_name, parsed_os, parsed_arch, |_| false)
}

fn detect_checksum_os(lower_name: &str) -> Option<DetectedOs> {
    if let Some(os) = detect_explicit_os(lower_name) {
        return Some(os);
    }
    if contains_word(lower_name, "msi")
        || contains_word(lower_name, "exe")
        || ["msix", "msixbundle", "appx", "appxbundle"]
            .iter()
            .any(|word| contains_word(lower_name, word))
    {
        return Some(DetectedOs::Windows);
    }
    if contains_word(lower_name, "dmg")
        || contains_word(lower_name, "pkg")
        || contains_word(lower_name, "apple")
        || lower_name.contains(".app.")
    {
        return Some(DetectedOs::MacOS);
    }
    if contains_word(lower_name, "appimage")
        || contains_word(lower_name, "deb")
        || contains_word(lower_name, "rpm")
        || contains_word(lower_name, "flatpak")
        || contains_word(lower_name, "snap")
    {
        return Some(DetectedOs::Linux);
    }
    if contains_word(lower_name, "apk") {
        return Some(DetectedOs::Android);
    }
    if contains_word(lower_name, "ios") || contains_word(lower_name, "ipa") {
        return Some(DetectedOs::NonDesktop);
    }
    None
}

#[cfg(test)]
mod host_facts_tests {
    use super::*;
    #[test]
    fn apk_checksums_are_device_independent_and_excluded_on_desktop() {
        assert!(
            checksum_asset_platform_eligible_for(
                "com.example.app.arm64-v8a.apk.sha256",
                "android",
                "x86_64"
            )
            .0
        );
        for file in ["tool-arm64.apk.sha256", "tool-android-arm64.apk.sha256"] {
            for os in [
                DetectedOs::Android,
                DetectedOs::Windows,
                DetectedOs::MacOS,
                DetectedOs::Linux,
            ] {
                let host = TargetHost::new(os, DetectedArch::X86_64);
                assert_eq!(
                    checksum_asset_platform_eligible_for_host(file, host).0,
                    os == DetectedOs::Android
                );
            }
        }
        assert!(
            !checksum_asset_platform_eligible_for(
                "tool-linux-arm64.apk.sha256",
                "android",
                "arm64"
            )
            .0
        );
    }

    #[test]
    fn sidecar_follows_confirmed_compatibility_not_host_arch_guess() {
        let windows = TargetHost::new(DetectedOs::Windows, DetectedArch::X86_64);
        let w32 = "tool-windows-x86.exe.sha256";
        assert!(!checksum_asset_platform_eligible_for_host(w32, windows).0);
        assert!(
            checksum_asset_platform_eligible_for_host(
                w32,
                windows.with_confirmed_guest(DetectedArch::X86)
            )
            .0
        );
        let mac = TargetHost::new(DetectedOs::MacOS, DetectedArch::Aarch64);
        let translated = mac.with_confirmed_guest(DetectedArch::X86_64);
        assert!(!checksum_asset_platform_eligible_for_host("tool-darwin-x64.dmg.sha256", mac).0);
        assert!(
            checksum_asset_platform_eligible_for_host("tool-darwin-x64.dmg.sha256", translated).0
        );
        assert!(!checksum_asset_platform_eligible_for_host(w32, translated).0);
        let linux = TargetHost::new(DetectedOs::Linux, DetectedArch::Aarch64);
        assert!(
            !checksum_asset_platform_eligible_for_host(
                "tool-linux-x64.tar.gz.sha256",
                linux.with_confirmed_guest(DetectedArch::X86_64)
            )
            .0
        );
        assert!(checksum_asset_platform_eligible_for_host("sha256sums", linux).0);
    }
}
