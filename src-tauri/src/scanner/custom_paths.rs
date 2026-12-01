//! 内置 `portable_dir` 与用户自定义本地扫描路径（`custom_scan_dirs`）发现器。
//! 严格只读文件系统与元数据（PE VERSIONINFO / Info.plist / .desktop / package.json），
//! 绝不启动子进程运行未知二进制的 `--version`。

use super::types::SourceKind;
use super::{AppScanner, ScanConfig, ScannedRawApp};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const SKIP_SCAN_DIR_NAMES: &[&str] = &[
    "node_modules",
    "cache",
    "caches",
    "__pycache__",
    "tmp",
    "temp",
    "logs",
    "crashdumps",
    "locales",
    "resources",
    "swiftshader",
];

const STANDARD_APP_SUBDIRS: &[&str] = &["bin", "app", "core", "x64", "win64", "amd64"];

fn is_skippable_dir_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with('.')
        || SKIP_SCAN_DIR_NAMES.contains(&lower.as_str())
}

fn is_standard_app_subdir_name(name: &str) -> bool {
    STANDARD_APP_SUBDIRS.contains(&name.trim().to_ascii_lowercase().as_str())
}

fn dir_name_string(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().trim().to_string())
        .unwrap_or_default()
}

fn sorted_dir_entries(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    paths
}

fn has_extension_ci(path: &Path, ext: &str) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn is_windows_cli_shim(path: &Path) -> bool {
    has_extension_ci(path, "cmd") || has_extension_ci(path, "ps1")
}

#[cfg(not(target_os = "windows"))]
fn is_non_exec_library_or_doc(path: &Path) -> bool {
    const IGNORED_EXTS: &[&str] = &[
        "dll", "so", "dylib", "a", "lib", "pdb", "txt", "md", "json", "toml", "yaml", "yml",
        "xml", "ini", "cfg", "conf", "log", "png", "jpg", "jpeg", "svg", "ico", "icns", "pak",
        "dat", "asar", "html", "css", "js", "mjs", "cjs", "ts", "map", "license", "pdf",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IGNORED_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

fn is_direct_cli_candidate(path: &Path) -> bool {
    if !path.is_file() || AppScanner::is_installer_or_cache_path(path) {
        return false;
    }
    let name = dir_name_string(path);
    if name.is_empty() || name.starts_with('.') {
        return false;
    }
    if AppScanner::is_auxiliary_executable_name(&name) {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        has_extension_ci(path, "exe") || is_windows_cli_shim(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        if has_extension_ci(path, "exe") || is_windows_cli_shim(path) {
            return true;
        }
        if is_non_exec_library_or_doc(path)
            || has_extension_ci(path, "appimage")
            || has_extension_ci(path, "desktop")
        {
            return false;
        }
        AppScanner::has_exec_permission(path)
    }
}

fn cli_priority_rank(path: &Path) -> u8 {
    if has_extension_ci(path, "exe") {
        3
    } else if has_extension_ci(path, "cmd") {
        2
    } else if has_extension_ci(path, "ps1") {
        1
    } else {
        3
    }
}

fn extract_appimage_name_version(path: &Path) -> (String, String) {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    const ARCH: &[&str] = &[
        "x86_64", "amd64", "aarch64", "arm64", "x64", "i386", "armhf",
    ];
    let parts: Vec<&str> = stem.split(['-', '_']).filter(|p| !p.is_empty()).collect();
    let mut name_parts: Vec<&str> = Vec::new();
    let mut version = String::new();
    let mut i = 0;
    while i < parts.len() {
        let p = parts[i];
        let lower = p.to_ascii_lowercase();
        let joined = parts
            .get(i + 1)
            .map(|n| format!("{lower}_{}", n.to_ascii_lowercase()));
        if ARCH.contains(&lower.as_str()) || joined.as_deref().is_some_and(|j| ARCH.contains(&j)) {
            break;
        }
        let v = p.strip_prefix(['v', 'V']).unwrap_or(p);
        if v.starts_with(|c: char| c.is_ascii_digit()) && v.contains('.') && !name_parts.is_empty()
        {
            version = v.to_string();
            break;
        }
        name_parts.push(p);
        i += 1;
    }
    let name = if name_parts.is_empty() {
        stem
    } else {
        name_parts.join(" ")
    };
    (name, version)
}

fn parse_plist_string_value(xml: &str, key_name: &str) -> Option<String> {
    let key_tag = format!("<key>{key_name}</key>");
    let pos = xml.find(&key_tag)?;
    let after = xml[pos + key_tag.len()..].trim_start();
    let body = after.strip_prefix("<string>")?;
    let end = body.find("</string>")?;
    let val = body[..end].trim();
    (!val.is_empty()).then(|| val.to_string())
}

fn extract_macos_app_bundle(bundle: &Path, source_kind: SourceKind) -> Option<ScannedRawApp> {
    if !bundle.is_dir() || !has_extension_ci(bundle, "app") {
        return None;
    }
    let bundle_str = bundle.to_string_lossy().to_string();
    let plist_path = bundle.join("Contents").join("Info.plist");
    let xml = std::fs::read_to_string(&plist_path).ok();
    let title = xml
        .as_deref()
        .and_then(|x| {
            parse_plist_string_value(x, "CFBundleDisplayName")
                .or_else(|| parse_plist_string_value(x, "CFBundleName"))
        })
        .unwrap_or_else(|| {
            bundle
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default()
        });
    if title.is_empty() {
        return None;
    }
    let version = xml
        .as_deref()
        .and_then(|x| {
            parse_plist_string_value(x, "CFBundleShortVersionString")
                .or_else(|| parse_plist_string_value(x, "CFBundleVersion"))
        })
        .unwrap_or_default();
    let bundle_id = xml
        .as_deref()
        .and_then(|x| parse_plist_string_value(x, "CFBundleIdentifier"));
    let exec_name = xml
        .as_deref()
        .and_then(|x| parse_plist_string_value(x, "CFBundleExecutable"));
    let binary = exec_name
        .as_deref()
        .map(|exe| bundle.join("Contents").join("MacOS").join(exe))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().to_string());

    Some(ScannedRawApp {
        display_name: title,
        display_version: version,
        install_location: Some(bundle_str.clone()),
        display_icon: binary.or(Some(bundle_str.clone())),
        installed_at: AppScanner::detect_path_installed_at(&bundle_str),
        registry_key: bundle_id,
        source_kind: Some(source_kind),
        ..Default::default()
    })
}

fn find_primary_binary_in_dir(dir: &Path, hint_name: &str) -> Option<String> {
    let config = ScanConfig::from(hint_name);
    if let Some(found) = AppScanner::find_exe_in_directory(dir, &config) {
        return Some(found);
    }
    for entry in sorted_dir_entries(dir) {
        if entry.is_dir() && has_extension_ci(&entry, "app") {
            return Some(entry.to_string_lossy().to_string());
        }
        if entry.is_file() && has_extension_ci(&entry, "appimage") {
            return Some(entry.to_string_lossy().to_string());
        }
        #[cfg(not(target_os = "windows"))]
        if is_direct_cli_candidate(&entry) {
            return Some(entry.to_string_lossy().to_string());
        }
    }
    None
}

fn detect_version_for_binary(binary_path: &str) -> String {
    let p = Path::new(binary_path);
    if has_extension_ci(p, "exe") {
        return AppScanner::read_exe_version(binary_path).unwrap_or_default();
    }
    if has_extension_ci(p, "appimage") {
        return extract_appimage_name_version(p).1;
    }
    String::new()
}

/// 扫描 ZStore 内置 `portable_dir`（一级 `<owner>-<repo>` 子目录）。
pub fn scan_portable_dir(base_dir: &Path) -> Vec<ScannedRawApp> {
    if !base_dir.is_dir() || AppScanner::is_cache_or_temp_directory(base_dir) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for child in sorted_dir_entries(base_dir) {
        if !child.is_dir() || AppScanner::is_cache_or_temp_directory(&child) {
            continue;
        }
        let dir_name = dir_name_string(&child);
        if is_skippable_dir_name(&dir_name) {
            continue;
        }
        let Some(exe_path) = find_primary_binary_in_dir(&child, &dir_name) else {
            continue;
        };
        let exe_p = Path::new(&exe_path);
        let display_version = if exe_p.is_dir() && has_extension_ci(exe_p, "app") {
            extract_macos_app_bundle(exe_p, SourceKind::PortableDir)
                .map(|a| a.display_version)
                .unwrap_or_default()
        } else {
            detect_version_for_binary(&exe_path)
        };
        let child_str = child.to_string_lossy().to_string();
        let installed_at = AppScanner::detect_path_installed_at(&exe_path)
            .or_else(|| AppScanner::detect_path_installed_at(&child_str));
        out.push(ScannedRawApp {
            display_name: dir_name.clone(),
            display_version,
            install_location: Some(child_str),
            display_icon: Some(exe_path),
            installed_at,
            registry_key: Some(dir_name),
            source_kind: Some(SourceKind::PortableDir),
            ..Default::default()
        });
    }
    out
}

fn parse_single_package_json_dir(dir: &Path, source_kind: SourceKind) -> Option<ScannedRawApp> {
    let pkg_path = dir.join("package.json");
    let text = std::fs::read_to_string(&pkg_path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let full_name = val.get("name").and_then(|v| v.as_str())?.trim().to_string();
    if full_name.is_empty() {
        return None;
    }
    let display_name = full_name
        .rsplit('/')
        .next()
        .unwrap_or(&full_name)
        .to_string();
    let display_version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let publisher = match val.get("author") {
        Some(serde_json::Value::String(s)) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Some(serde_json::Value::Object(map)) => map
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        _ => None,
    };
    let cli_command = match val.get("bin") {
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(display_name.clone()),
        Some(serde_json::Value::Object(map)) if !map.is_empty() => map
            .keys()
            .find(|k| k.eq_ignore_ascii_case(&display_name))
            .or_else(|| map.keys().next())
            .cloned(),
        _ => None,
    };
    let repo_raw = match val.get("repository") {
        Some(serde_json::Value::String(s)) => Some(s.trim().to_string()),
        Some(serde_json::Value::Object(map)) => map
            .get("url")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string()),
        _ => None,
    }
    .filter(|s| !s.is_empty())
    .or_else(|| {
        val.get("homepage")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    });

    let dir_str = dir.to_string_lossy().to_string();
    Some(ScannedRawApp {
        display_name,
        display_version,
        publisher,
        install_location: Some(dir_str.clone()),
        display_icon: None,
        installed_at: AppScanner::detect_path_installed_at(&dir_str),
        registry_key: Some(full_name.clone()),
        source_kind: Some(source_kind),
        repository_url: repo_raw,
        package_name: Some(full_name),
        cli_command,
        ..Default::default()
    })
}

fn probe_single_app_subdir(sub: &Path) -> Option<ScannedRawApp> {
    if !sub.is_dir() || AppScanner::is_cache_or_temp_directory(sub) {
        return None;
    }
    let dir_name = dir_name_string(sub);
    if is_skippable_dir_name(&dir_name) {
        return None;
    }
    if has_extension_ci(sub, "app") {
        return extract_macos_app_bundle(sub, SourceKind::CustomDir);
    }
    if sub.join("package.json").is_file() {
        if let Some(pkg) = parse_single_package_json_dir(sub, SourceKind::CustomDir) {
            return Some(pkg);
        }
    }
    let exe_path = find_primary_binary_in_dir(sub, &dir_name)?;
    let exe_p = Path::new(&exe_path);
    if exe_p.is_dir() && has_extension_ci(exe_p, "app") {
        return extract_macos_app_bundle(exe_p, SourceKind::CustomDir);
    }
    let sub_str = sub.to_string_lossy().to_string();
    let display_version = detect_version_for_binary(&exe_path);
    Some(ScannedRawApp {
        display_name: dir_name,
        display_version,
        install_location: Some(sub_str.clone()),
        display_icon: Some(exe_path.clone()),
        installed_at: AppScanner::detect_path_installed_at(&exe_path)
            .or_else(|| AppScanner::detect_path_installed_at(&sub_str)),
        source_kind: Some(SourceKind::CustomDir),
        ..Default::default()
    })
}

fn emit_bare_cli_candidates(direct_clis: &[PathBuf]) -> Vec<ScannedRawApp> {
    let mut best_by_stem: Vec<(String, PathBuf, u8)> = Vec::new();
    for path in direct_clis {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        if stem.is_empty() {
            continue;
        }
        let rank = cli_priority_rank(path);
        let key = stem.to_ascii_lowercase();
        if let Some(existing) = best_by_stem
            .iter_mut()
            .find(|(k, _, _)| *k == key)
        {
            if rank > existing.2 {
                *existing = (key, path.clone(), rank);
            }
        } else {
            best_by_stem.push((key, path.clone(), rank));
        }
    }

    let mut out = Vec::with_capacity(best_by_stem.len());
    for (_, path, _) in best_by_stem {
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .unwrap_or_default();
        let path_str = path.to_string_lossy().to_string();
        let display_version = detect_version_for_binary(&path_str);
        out.push(ScannedRawApp {
            display_name: stem.clone(),
            display_version,
            install_location: Some(path_str.clone()),
            display_icon: Some(path_str.clone()),
            installed_at: AppScanner::detect_path_installed_at(&path_str),
            source_kind: Some(SourceKind::CustomDir),
            cli_command: Some(stem),
            ..Default::default()
        });
    }
    out
}

/// 扫描用户自定义目录（最大深度 <= 2；失效目录静默返回空；绝不执行扫描到的二进制）。
pub fn scan_custom_dir(dir: &Path) -> Vec<ScannedRawApp> {
    if !dir.is_dir() || AppScanner::is_cache_or_temp_directory(dir) {
        return Vec::new();
    }

    let dir_name = dir_name_string(dir);
    // 形态 4：自定义 Node 全局目录（目录本身为 node_modules 或直接包含 node_modules/）
    if let Some(root) = super::node_pm::resolve_custom_node_root(dir) {
        return super::node_pm::scan_node_modules_dir(
            &root.node_modules_dir,
            root.bin_dir.as_deref(),
            root.source_kind,
        );
    }

    // 形态 2a：目录本身为 macOS *.app bundle
    if has_extension_ci(dir, "app") {
        return extract_macos_app_bundle(dir, SourceKind::CustomDir)
            .into_iter()
            .collect();
    }

    // 形态 2b：目录根直接包含 package.json
    if dir.join("package.json").is_file() {
        if let Some(pkg) = parse_single_package_json_dir(dir, SourceKind::CustomDir) {
            return vec![pkg];
        }
    }

    let entries = sorted_dir_entries(dir);
    let mut direct_clis: Vec<PathBuf> = Vec::new();
    let mut direct_appimages: Vec<PathBuf> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut has_non_standard_app_subdir = false;

    for entry in entries {
        if entry.is_dir() {
            let sub_name = dir_name_string(&entry);
            if !is_skippable_dir_name(&sub_name) && !AppScanner::is_cache_or_temp_directory(&entry) {
                if !is_standard_app_subdir_name(&sub_name) {
                    has_non_standard_app_subdir = true;
                }
                subdirs.push(entry);
            }
        } else if entry.is_file() {
            if has_extension_ci(&entry, "appimage") {
                direct_appimages.push(entry);
            } else if is_direct_cli_candidate(&entry) {
                direct_clis.push(entry);
            }
        }
    }

    let norm_dir_name = AppScanner::normalize_fs_token(&dir_name);
    let has_shim = direct_clis.iter().any(|p| is_windows_cli_shim(p));
    let matching_direct_exe = direct_clis.iter().find(|p| {
        has_extension_ci(p, "exe")
            && p.file_stem()
                .map(|s| AppScanner::normalize_fs_token(&s.to_string_lossy()) == norm_dir_name)
                .unwrap_or(false)
    });

    // 形态 2c：单个应用目录（含与目录同名主程序，或唯一直接可执行文件且无 CLI shim / 子应用）
    if !has_shim {
        if let Some(main_exe) = matching_direct_exe {
            let exe_str = main_exe.to_string_lossy().to_string();
            let dir_str = dir.to_string_lossy().to_string();
            return vec![ScannedRawApp {
                display_name: dir_name,
                display_version: detect_version_for_binary(&exe_str),
                install_location: Some(dir_str.clone()),
                display_icon: Some(exe_str.clone()),
                installed_at: AppScanner::detect_path_installed_at(&exe_str)
                    .or_else(|| AppScanner::detect_path_installed_at(&dir_str)),
                source_kind: Some(SourceKind::CustomDir),
                ..Default::default()
            }];
        }
        if direct_clis.len() == 1 && !has_non_standard_app_subdir && direct_appimages.is_empty() {
            let exe_str = direct_clis[0].to_string_lossy().to_string();
            let dir_str = dir.to_string_lossy().to_string();
            return vec![ScannedRawApp {
                display_name: dir_name,
                display_version: detect_version_for_binary(&exe_str),
                install_location: Some(dir_str.clone()),
                display_icon: Some(exe_str.clone()),
                installed_at: AppScanner::detect_path_installed_at(&exe_str)
                    .or_else(|| AppScanner::detect_path_installed_at(&dir_str)),
                source_kind: Some(SourceKind::CustomDir),
                ..Default::default()
            }];
        }
    }

    // 形态 3：裸 CLI 可执行目录（平铺多个可执行文件，或包含 .cmd/.ps1 CLI shim）
    if direct_clis.len() >= 2 || (has_shim && !direct_clis.is_empty()) {
        return emit_bare_cli_candidates(&direct_clis);
    }

    // 形态 1：多应用父目录（遍历一级子目录 + 直接平铺 AppImage，深度 <= 2）
    let mut out = Vec::new();
    let mut seen_locs: HashSet<String> = HashSet::new();

    for appimage in direct_appimages {
        let p_str = appimage.to_string_lossy().to_string();
        let (name, version) = extract_appimage_name_version(&appimage);
        if seen_locs.insert(p_str.to_ascii_lowercase()) {
            out.push(ScannedRawApp {
                display_name: name,
                display_version: version,
                install_location: Some(p_str.clone()),
                display_icon: Some(p_str.clone()),
                installed_at: AppScanner::detect_path_installed_at(&p_str),
                source_kind: Some(SourceKind::CustomDir),
                ..Default::default()
            });
        }
    }

    let mut standard_subdir_only = !subdirs.is_empty();
    for sub in &subdirs {
        if !is_standard_app_subdir_name(&dir_name_string(sub)) {
            standard_subdir_only = false;
            if let Some(app) = probe_single_app_subdir(sub) {
                let key = app
                    .install_location
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if seen_locs.insert(key) {
                    out.push(app);
                }
            }
        }
    }

    // 若目录下仅存在 `bin/`、`app/`、`Core/` 等标准结构子目录，则视为形态 2 单应用目录回退
    if out.is_empty() && standard_subdir_only {
        if let Some(exe_path) = AppScanner::find_exe_in_directory(dir, &ScanConfig::from(dir_name.as_str())) {
            let dir_str = dir.to_string_lossy().to_string();
            out.push(ScannedRawApp {
                display_name: dir_name,
                display_version: detect_version_for_binary(&exe_path),
                install_location: Some(dir_str.clone()),
                display_icon: Some(exe_path.clone()),
                installed_at: AppScanner::detect_path_installed_at(&exe_path)
                    .or_else(|| AppScanner::detect_path_installed_at(&dir_str)),
                source_kind: Some(SourceKind::CustomDir),
                ..Default::default()
            });
        }
    }

    out
}
