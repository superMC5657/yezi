//! 内置 `portable_dir`、`shared_dir` 与用户自定义本地扫描路径（`custom_scan_dirs`）发现器。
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
    lower.is_empty() || lower.starts_with('.') || SKIP_SCAN_DIR_NAMES.contains(&lower.as_str())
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
    let Ok(entries) = crate::scan_io::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| crate::scan_io::plain_metadata(p).is_some())
        .collect();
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

/// 命令名只去掉 Windows 程序和启动脚本的后缀，保留 `python3.12` 里的点。
pub(crate) fn cli_name(path: &Path) -> String {
    if has_extension_ci(path, "exe") || is_windows_cli_shim(path) {
        path.file_stem()
            .map(|name| name.to_string_lossy().trim().to_string())
            .unwrap_or_default()
    } else {
        dir_name_string(path)
    }
}

#[cfg(not(target_os = "windows"))]
fn is_non_exec_library_or_doc(path: &Path) -> bool {
    const IGNORED_EXTS: &[&str] = &[
        "dll", "so", "dylib", "a", "lib", "pdb", "txt", "md", "json", "toml", "yaml", "yml", "xml",
        "ini", "cfg", "conf", "log", "png", "jpg", "jpeg", "svg", "ico", "icns", "pak", "dat",
        "asar", "html", "css", "js", "mjs", "cjs", "ts", "map", "license", "pdf",
    ];
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IGNORED_EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// uv installs small PE launchers with an embedded Python entry point.
/// They are ordinary files, so link and sidecar checks cannot identify them.
pub fn is_uv_launcher(path: &Path) -> bool {
    use std::io::Read;
    if !has_extension_ci(path, "exe") {
        return false;
    }
    const MAX: u64 = 1024 * 1024;
    let Some(meta) = crate::scan_io::plain_metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() > MAX {
        return false;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    if file.take(MAX).read_to_end(&mut bytes).is_err() || !bytes.starts_with(b"MZ") {
        return false;
    }
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    contains(br#"<assemblyIdentity name="uv.Trampoline""#)
        || (contains(b"uv trampoline failed to spawn Python") && contains(b"__main__.py"))
}

/// 独立运行的程序文件：不含脚本与 AppImage。
pub(crate) fn is_program_file(path: &Path) -> bool {
    is_direct_cli_candidate(path) && !is_windows_cli_shim(path)
}

fn is_direct_cli_candidate(path: &Path) -> bool {
    if !path.is_file() || AppScanner::is_installer_or_cache_path(path) {
        return false;
    }
    let name = dir_name_string(path);
    if name.is_empty() || name.starts_with('.') {
        return false;
    }
    if AppScanner::is_auxiliary_executable_name(&name) || is_uv_launcher(path) {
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
    parse_appimage_stem(&path.file_stem().unwrap_or_default().to_string_lossy())
}

/// AppImage 文件名 → (名称, 版本)：`Motrix-1.8.19-x86_64` → (`Motrix`, `1.8.19`)。
pub fn parse_appimage_stem(stem: &str) -> (String, String) {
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
        // `x86_64` 被 `_` 拆成两段，此处重新拼回识别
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
        stem.to_string()
    } else {
        name_parts.join(" ")
    };
    (name, version)
}

#[test]
fn appimage_scan_paths_agree_on_version_and_architecture_suffixes() {
    for (stem, name, version) in [
        ("编辑器-Pro-V2.4.0-X86_64", "编辑器 Pro", "2.4.0"),
        ("My_Tool-X86_64-1.2", "My Tool", ""),
        ("App-arm64", "App", ""),
        ("x64", "x64", ""),
    ] {
        let filename = format!("{stem}.AppImage");
        let parsed = extract_appimage_name_version(Path::new(&filename));
        assert_eq!(parsed, (name.to_owned(), version.to_owned()));
        assert_eq!(parsed, crate::linux::parse_appimage_stem(stem));
    }
}

fn extract_macos_app_bundle(bundle: &Path, source_kind: SourceKind) -> Option<ScannedRawApp> {
    if !bundle.is_dir() || !has_extension_ci(bundle, "app") {
        return None;
    }
    let bundle_str = bundle.to_string_lossy().to_string();
    let plist_path = bundle.join("Contents").join("Info.plist");
    let meta = crate::scan_io::plain_dir(&bundle.join("Contents"))
        .then(|| super::macos::read_info_plist(&plist_path))
        .flatten();
    let title = meta
        .as_ref()
        .and_then(|m| m.title())
        .map(str::to_owned)
        .or_else(|| bundle.file_stem()?.to_str().map(str::to_owned))?;
    if title.is_empty() {
        return None;
    }
    let version = meta
        .as_ref()
        .and_then(|m| m.version_string())
        .unwrap_or_default()
        .to_owned();
    let bundle_id = meta.as_ref().and_then(|m| m.identifier.clone());
    let binary = meta
        .as_ref()
        .and_then(|m| super::macos::checked_bundle_program(bundle, m))
        .map(|p| p.to_string_lossy().into_owned());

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

/// 扫描 YeZi 内置 `portable_dir`（一级 `<owner>-<repo>` 子目录）。
pub fn scan_portable_dir(base_dir: &Path) -> Vec<ScannedRawApp> {
    if !crate::scan_io::plain_dir(base_dir) || AppScanner::is_cache_or_temp_directory(base_dir) {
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
            portable_owner: crate::paths::portable_manifest(&child)
                .filter(|manifest| manifest.schema == 1)
                .and_then(|manifest| manifest.app_id)
                .map(|id| yezi_model::canonical_lookup_id(&id)),
            source_kind: Some(SourceKind::PortableDir),
            ..Default::default()
        });
    }
    out
}

/// 目录根直接包含 `package.json` 的单个 Node 工具目录，与全局 `node_modules` 内的包同一解析口径。
fn parse_single_package_json_dir(dir: &Path) -> Option<ScannedRawApp> {
    if !crate::scan_io::plain_file(&dir.join("package.json")) {
        return None;
    }
    super::node_pm::parse_package_json_file(dir, None, SourceKind::CustomDir)
}

/// 由目录与主程序构造单应用候选（版本取主程序元数据，安装时间优先取主程序）。
fn single_app_candidate(display_name: String, dir: &Path, binary: &str) -> ScannedRawApp {
    let dir_str = dir.to_string_lossy().to_string();
    ScannedRawApp {
        display_name,
        display_version: detect_version_for_binary(binary),
        install_location: Some(dir_str.clone()),
        display_icon: Some(binary.to_string()),
        installed_at: AppScanner::detect_path_installed_at(binary)
            .or_else(|| AppScanner::detect_path_installed_at(&dir_str)),
        source_kind: Some(SourceKind::CustomDir),
        ..Default::default()
    }
}

/// Linux 便携应用子目录中的 `.desktop`：取 `Name` / `X-AppImage-Version`，`Exec` 相对路径按子目录解析。
#[cfg(any(target_os = "linux", test))]
fn probe_desktop_entry_in_dir(sub: &Path) -> Option<ScannedRawApp> {
    sorted_dir_entries(sub)
        .into_iter()
        .filter(|p| p.is_file() && has_extension_ci(p, "desktop"))
        .find_map(|desktop| {
            let content = std::fs::read_to_string(&desktop).ok()?;
            let stem = desktop.file_stem()?.to_string_lossy().to_string();
            let parsed = super::linux::parse_desktop_entry_content(&stem, &content)?;
            let binary = parsed
                .exec_bin
                .as_deref()
                .or(parsed.try_exec.as_deref())
                .and_then(|exec| {
                    let p = Path::new(exec);
                    let relative = if p.is_absolute() {
                        p.strip_prefix(sub).ok()?
                    } else {
                        p
                    };
                    crate::scan_io::plain_child(sub, relative)
                })
                .filter(|p| p.is_file())
                .map(|p| p.to_string_lossy().to_string());
            let sub_str = sub.to_string_lossy().to_string();
            Some(ScannedRawApp {
                display_name: parsed.name,
                display_version: parsed.version,
                installed_at: binary
                    .as_deref()
                    .and_then(AppScanner::detect_path_installed_at)
                    .or_else(|| AppScanner::detect_path_installed_at(&sub_str)),
                display_icon: binary,
                install_location: Some(sub_str),
                registry_key: Some(stem),
                source_kind: Some(SourceKind::CustomDir),
                ..Default::default()
            })
        })
}

#[cfg(not(any(target_os = "linux", test)))]
fn probe_desktop_entry_in_dir(_sub: &Path) -> Option<ScannedRawApp> {
    None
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
    if let Some(pkg) = parse_single_package_json_dir(sub) {
        return Some(pkg);
    }
    if let Some(entry) = probe_desktop_entry_in_dir(sub) {
        return Some(entry);
    }
    let exe_path = find_primary_binary_in_dir(sub, &dir_name)?;
    let exe_p = Path::new(&exe_path);
    if exe_p.is_dir() && has_extension_ci(exe_p, "app") {
        return extract_macos_app_bundle(exe_p, SourceKind::CustomDir);
    }
    Some(single_app_candidate(dir_name, sub, &exe_path))
}

/// 平铺的单个 AppImage：名称与版本取自文件名。
fn appimage_candidate(path: &Path, source_kind: SourceKind) -> ScannedRawApp {
    let path_str = path.to_string_lossy().to_string();
    let (display_name, display_version) = extract_appimage_name_version(path);
    ScannedRawApp {
        display_name,
        display_version,
        install_location: Some(path_str.clone()),
        installed_at: AppScanner::detect_path_installed_at(&path_str),
        display_icon: Some(path_str),
        source_kind: Some(source_kind),
        ..Default::default()
    }
}

pub(crate) fn is_usable_shared_dir(dir: &Path) -> bool {
    let raw = dir.to_string_lossy();
    !yezi_model::path_utils::is_windows_network_path(&raw)
        && !crate::scan_dirs::is_drive_or_root_path(&raw)
        && !crate::scan_dirs::is_protected_system_scan_dir(&raw)
        && dir.is_absolute()
        && crate::scan_io::plain_dir(dir)
        && !AppScanner::is_cache_or_temp_directory(dir)
        // 便携安装的辅助程序不能因为目录设置重合而成为无归属的独立程序。
        && dir.join(yezi_model::path_utils::YEZI_MANIFEST_FILE)
            .symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// 确认扫描出的普通程序仍是当前共享目录的直接子文件。链接须另行核对本体。
pub fn is_shared_program(dir: &Path, entry: &Path) -> bool {
    let key = |dir: &Path| yezi_model::path_utils::shared_dir_key(dir, cfg!(windows));
    entry.parent().is_some_and(|parent| key(parent) == key(dir))
        && is_usable_shared_dir(dir)
        && crate::scan_io::plain_file(entry)
        && (has_extension_ci(entry, "appimage") || is_program_file(entry))
}

/// 扫描 `shared_dir`：与其他程序共用的目录，每个程序文件各自是一个应用。
/// 不进入子目录，也不收 `.cmd` / `.ps1`：它们只是启动装在别处的程序。
/// 链接由 [`scan_shared_links`] 单独识别。
pub fn scan_shared_dir(dir: &Path) -> Vec<ScannedRawApp> {
    if !is_usable_shared_dir(dir) {
        return Vec::new();
    }
    let (appimages, programs): (Vec<_>, Vec<_>) = sorted_dir_entries(dir)
        .into_iter()
        .filter(|path| path.is_file())
        .partition(|path| has_extension_ci(path, "appimage"));
    let programs: Vec<_> = programs
        .into_iter()
        .filter(|path| is_program_file(path))
        .collect();
    let mut out = emit_bare_cli_candidates(&programs, SourceKind::SharedDir);
    out.extend(
        appimages
            .iter()
            .map(|path| appimage_candidate(path, SourceKind::SharedDir)),
    );
    out
}

/// 直接放在 `shared_dir` 里的程序链接。安装路径是链接本身：本体的路径随自更新改变。
/// 多个链接指向同一程序时只取名字最短的那个（`uv` 而不是 `uvx`）。
pub fn scan_shared_links(dir: &Path) -> Vec<ScannedRawApp> {
    if !is_usable_shared_dir(dir) {
        return Vec::new();
    }
    let Ok(entries) = crate::scan_io::read_dir(dir) else {
        return Vec::new();
    };
    let mut links: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| crate::linked::is_link(path))
        .collect();
    links.sort_by_key(|path| (path.as_os_str().len(), path.clone()));
    let mut seen = HashSet::new();
    links
        .into_iter()
        .filter_map(|link| {
            let program = crate::linked::resolve(&link)?;
            let target = program.target.to_string_lossy().into_owned();
            let name = cli_name(&link);
            if name.is_empty() || !seen.insert(super::version::normalize_path(&target)) {
                return None;
            }
            let path = link.to_string_lossy().into_owned();
            Some(ScannedRawApp {
                display_name: name.clone(),
                display_version: program.version,
                install_location: Some(path.clone()),
                display_icon: Some(path),
                installed_at: AppScanner::detect_path_installed_at(&target),
                source_kind: Some(SourceKind::SharedDir),
                cli_command: Some(name),
                link_target: Some(target),
                ..Default::default()
            })
        })
        .collect()
}

fn emit_bare_cli_candidates(
    direct_clis: &[PathBuf],
    source_kind: SourceKind,
) -> Vec<ScannedRawApp> {
    let mut best_by_stem: Vec<(String, PathBuf, u8)> = Vec::new();
    for path in direct_clis {
        let stem = cli_name(path);
        if stem.is_empty() {
            continue;
        }
        let rank = cli_priority_rank(path);
        let key = stem.to_ascii_lowercase();
        if let Some(existing) = best_by_stem.iter_mut().find(|(k, _, _)| *k == key) {
            if rank > existing.2 {
                *existing = (key, path.clone(), rank);
            }
        } else {
            best_by_stem.push((key, path.clone(), rank));
        }
    }

    let mut out = Vec::with_capacity(best_by_stem.len());
    for (_, path, _) in best_by_stem {
        let stem = cli_name(&path);
        let path_str = path.to_string_lossy().to_string();
        let display_version = detect_version_for_binary(&path_str);
        out.push(ScannedRawApp {
            display_name: stem.clone(),
            display_version,
            install_location: Some(path_str.clone()),
            display_icon: Some(path_str.clone()),
            installed_at: AppScanner::detect_path_installed_at(&path_str),
            source_kind: Some(source_kind),
            cli_command: Some(stem),
            ..Default::default()
        });
    }
    out
}

/// 扫描用户自定义目录（最大深度 <= 2；失效目录静默返回空；绝不执行扫描到的二进制）。
/// 判定顺序：形态 4（Node 全局目录）→ 形态 2（单应用目录）→ 形态 1（多应用父目录）→ 形态 3（裸 CLI 目录）。
/// 父目录同时平铺了可执行文件时，形态 1 的子目录应用与形态 3 的裸 CLI 一并保留。
pub fn scan_custom_dir(dir: &Path) -> Vec<ScannedRawApp> {
    if !crate::scan_io::plain_dir(dir) || AppScanner::is_cache_or_temp_directory(dir) {
        return Vec::new();
    }

    // 形态 4：自定义 Node 全局目录（目录本身为 node_modules 或直接包含 node_modules/）
    if let Some(root) = super::node_pm::resolve_custom_node_root(dir) {
        return super::node_pm::scan_node_dir(&root, true);
    }

    // 形态 2：目录本身为 macOS *.app bundle，或目录根直接包含 package.json
    if has_extension_ci(dir, "app") {
        return extract_macos_app_bundle(dir, SourceKind::CustomDir)
            .into_iter()
            .collect();
    }
    if let Some(pkg) = parse_single_package_json_dir(dir) {
        return vec![pkg];
    }

    let dir_name = dir_name_string(dir);
    let mut direct_clis: Vec<PathBuf> = Vec::new();
    let mut direct_appimages: Vec<PathBuf> = Vec::new();
    let mut app_subdirs: Vec<PathBuf> = Vec::new();
    let mut has_standard_subdir = false;

    for entry in sorted_dir_entries(dir) {
        if entry.is_dir() {
            let sub_name = dir_name_string(&entry);
            if is_skippable_dir_name(&sub_name) || AppScanner::is_cache_or_temp_directory(&entry) {
                continue;
            }
            if is_standard_app_subdir_name(&sub_name) {
                has_standard_subdir = true;
            } else {
                app_subdirs.push(entry);
            }
        } else if entry.is_file() {
            if has_extension_ci(&entry, "appimage") {
                direct_appimages.push(entry);
            } else if is_direct_cli_candidate(&entry) {
                direct_clis.push(entry);
            }
        }
    }

    // 形态 2：与目录同名的主程序，或唯一可执行文件且没有 CLI shim / 子应用 / AppImage
    let has_shim = direct_clis.iter().any(|p| is_windows_cli_shim(p));
    if !has_shim {
        let norm_dir_name = AppScanner::normalize_fs_token(&dir_name);
        let matching_exe = direct_clis.iter().find(|p| {
            has_extension_ci(p, "exe")
                && p.file_stem().is_some_and(|s| {
                    AppScanner::normalize_fs_token(&s.to_string_lossy()) == norm_dir_name
                })
        });
        let sole_exe =
            (direct_clis.len() == 1 && app_subdirs.is_empty() && direct_appimages.is_empty())
                .then(|| &direct_clis[0]);
        if let Some(main_exe) = matching_exe.or(sole_exe) {
            return vec![single_app_candidate(
                dir_name,
                dir,
                &main_exe.to_string_lossy(),
            )];
        }
    }

    // 形态 1：多应用父目录（一级子目录 + 直接平铺的 AppImage，深度 <= 2）
    let mut out: Vec<ScannedRawApp> = Vec::new();
    let mut seen_locs: HashSet<String> = HashSet::new();
    let mut push_unique = |app: ScannedRawApp, out: &mut Vec<ScannedRawApp>| {
        let key = app
            .install_location
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        if seen_locs.insert(key) {
            out.push(app);
        }
    };
    for appimage in &direct_appimages {
        push_unique(
            appimage_candidate(appimage, SourceKind::CustomDir),
            &mut out,
        );
    }
    for sub in &app_subdirs {
        if let Some(app) = probe_single_app_subdir(sub) {
            push_unique(app, &mut out);
        }
    }

    // 形态 3：裸 CLI 可执行目录（平铺多个可执行文件，或包含 .cmd/.ps1 CLI shim）
    if direct_clis.len() >= 2 || (has_shim && !direct_clis.is_empty()) {
        for app in emit_bare_cli_candidates(&direct_clis, SourceKind::CustomDir) {
            push_unique(app, &mut out);
        }
    }

    // 仅有 `bin/`、`app/`、`Core/` 等标准结构子目录：按单应用目录回退
    if out.is_empty() && has_standard_subdir && app_subdirs.is_empty() {
        if let Some(exe_path) =
            AppScanner::find_exe_in_directory(dir, &ScanConfig::from(dir_name.as_str()))
        {
            out.push(single_app_candidate(dir_name, dir, &exe_path));
        }
    }

    out
}
