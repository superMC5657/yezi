//! Display-domain rules for the installed inventory (pure inputs only).

use crate::coord::canonical_lookup_id;
use crate::models::{InstalledApp, UpdateItem, UpdateRule};
use std::collections::HashMap;

pub const INSTALL_METHOD_LABELS: &[(&str, &str)] = &[
    ("msi", "MSI"),
    ("setup_exe", "Setup"),
    ("installer", "Installer"),
    ("portable_zip", "Portable"),
    ("portable_tarball", "Portable"),
    ("portable_binary", "Portable"),
    ("dmg", "DMG"),
    ("pkg", "PKG"),
    ("deb", "DEB"),
    ("rpm", "RPM"),
    ("appimage", "AppImage"),
    ("winget", "WinGet"),
    ("external", "External"),
    ("scanned", "Local"),
    ("system_import", "Local"),
    ("npm", "npm"),
    ("pnpm", "pnpm"),
    ("yarn", "Yarn"),
    ("bun", "Bun"),
];

/// Unknown methods keep the trimmed label (the Tauri display contract).
pub fn format_install_method_label(method: &str) -> &str {
    let method = method.trim();
    INSTALL_METHOD_LABELS
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(method))
        .map_or(method, |(_, label)| label)
}

/// Known package formats imply a platform; unknown/local records inherit their host.
pub fn infer_installed_fallback_platforms(install_method: &str, host: &str) -> Vec<String> {
    let method = install_method.trim().to_ascii_lowercase();
    let platform = match method.as_str() {
        "msi" | "setup_exe" | "winget" => "windows",
        "dmg" | "pkg" => "macos",
        "deb" | "rpm" | "appimage" => "linux",
        _ => host,
    };
    vec![platform.to_string()]
}

/// Shared byte precision: one decimal for KB/MB, two for GB.
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if bytes < KB {
        return format!("{bytes} B");
    }
    let (unit, label, digits) = if bytes < MB {
        (KB, "KB", 1)
    } else if bytes < GB {
        (MB, "MB", 1)
    } else {
        (GB, "GB", 2)
    };
    let scale = 10u128.pow(digits as u32);
    let scaled = (u128::from(bytes) * scale + u128::from(unit / 2)) / u128::from(unit);
    format!("{}.{:0digits$} {label}", scaled / scale, scaled % scale)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstalledRuleStats {
    pub all_count: usize,
    pub updatable_count: usize,
    pub frozen_count: usize,
    pub hidden_count: usize,
}

/// 选出已安装、未隐藏且未锁定的可用更新项（保持已装列表顺序）。
pub fn select_updatable_installed(
    installed_apps: &[InstalledApp],
    rules_by_id: &HashMap<String, UpdateRule>,
    updates_by_id: &HashMap<String, UpdateItem>,
) -> Vec<UpdateItem> {
    let mut out = Vec::new();
    for app in installed_apps {
        let key = canonical_lookup_id(&app.app_id);
        if let Some(rule) = rules_by_id.get(&key) {
            if rule.is_hidden || rule.is_frozen {
                continue;
            }
        }
        if let Some(update) = updates_by_id.get(&key) {
            out.push(update.clone());
        }
    }
    out
}

/// 统计当前可见集下的 `全部 / 更新 / 锁定` 数量（排除 `is_hidden`）与 `已隐藏` 数量。
pub fn compute_installed_stats(
    installed_apps: &[InstalledApp],
    rules_by_id: &HashMap<String, UpdateRule>,
    updates_by_id: &HashMap<String, UpdateItem>,
) -> InstalledRuleStats {
    let mut all_count = 0;
    let mut frozen_count = 0;
    let mut hidden_count = 0;
    let mut updatable_count = 0;

    for app in installed_apps {
        let key = canonical_lookup_id(&app.app_id);
        let rule = rules_by_id.get(&key);
        if rule.is_some_and(|row| row.is_hidden) {
            hidden_count += 1;
        } else {
            all_count += 1;
            if rule.is_some_and(|row| row.is_frozen) {
                frozen_count += 1;
            } else if updates_by_id.contains_key(&key) {
                updatable_count += 1;
            }
        }
    }

    InstalledRuleStats {
        all_count,
        updatable_count,
        frozen_count,
        hidden_count,
    }
}
