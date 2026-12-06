use super::paths;
use super::plan;
use super::portable::{
    clean_portable_binary_name, create_dir_all_tracked, rename_dir_with_retry, sibling_temp_dir,
    unpack_archive_to_staging, StagingDirGuard,
};
use super::AssetKind;
use crate::release_assets::DetectedOs;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static FILE_STAGE_NONCE: AtomicU64 = AtomicU64::new(0);

fn sibling_temp_file(target_file: &Path, tag: &str) -> Result<PathBuf, String> {
    let parent = target_file
        .parent()
        .ok_or_else(|| format!("目标文件缺少父目录: {}", target_file.display()))?;
    let base_name = target_file
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("bin");
    let nonce = FILE_STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(
        ".{}.yezi-{}-{}-{}",
        base_name,
        tag,
        std::process::id(),
        nonce
    )))
}

pub(crate) struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            if p.exists() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn is_lock_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32))
}

fn rename_file_with_retry<F>(from: &Path, to: &Path, mut rename_fn: F) -> io::Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let mut last_err: Option<io::Error> = None;
    for attempt in 0..5 {
        match rename_fn(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let transient = cfg!(target_os = "windows") && is_lock_error(&e);
                last_err = Some(e);
                if !transient || attempt == 4 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("rename failed")))
}

/// 预检目标父目录是否位于安全本地路径且当前进程拥有写权限。
pub fn preflight_parent_writable(parent_dir: &Path) -> Result<(), String> {
    let raw = parent_dir.to_string_lossy();
    if paths::is_windows_network_path(&raw) {
        return Err(format!(
            "拒绝写入网络共享路径 (UNC): {}",
            parent_dir.display()
        ));
    }
    if !parent_dir.is_dir() {
        return Err(format!("目标父目录不存在: {}", parent_dir.display()));
    }
    let nonce = FILE_STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let probe = parent_dir.join(format!(
        ".yezi-write-probe-{}-{}",
        std::process::id(),
        nonce
    ));
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(mut f) => {
            let _ = f.flush();
            drop(f);
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(format!(
            "目标目录权限不足或不可写 ({}): {}",
            parent_dir.display(),
            e
        )),
    }
}

/// 校验并解析单文件原地替换的安全目标（保护外部包管理器与系统目录；普通用户软链更新其真实目标并保持软链完整）。
pub fn resolve_safe_file_target(target_file: &Path) -> Result<PathBuf, String> {
    let raw = target_file.to_string_lossy();
    if raw.trim().is_empty() || paths::is_windows_network_path(&raw) {
        return Err(format!("目标文件路径非法: {}", target_file.display()));
    }

    if let Some((pm, pkg)) = plan::detect_external_pm(target_file, None) {
        let cmd = pm.suggested_upgrade_command(pkg.as_deref(), "app");
        return Err(format!(
            "目标路径位于 {} 受管目录中，已拒绝直接覆写（请使用 `{}`）",
            pm.display_name(),
            cmd
        ));
    }

    let meta = std::fs::symlink_metadata(target_file);
    let resolved = match meta {
        Ok(m) if m.file_type().is_symlink() => {
            let real = std::fs::canonicalize(target_file)
                .map_err(|e| format!("无法解析符号链接目标 ({}): {}", target_file.display(), e))?;
            if let Some((pm, pkg)) = plan::detect_external_pm(target_file, Some(&real)) {
                let cmd = pm.suggested_upgrade_command(pkg.as_deref(), "app");
                return Err(format!(
                    "符号链接指向 {} 受管目录 ({})，已拒绝覆写；请使用 `{}`",
                    pm.display_name(),
                    real.display(),
                    cmd
                ));
            }
            if crate::scanner::scan_dirs::is_protected_system_scan_dir(&real.to_string_lossy())
                || crate::scanner::scan_dirs::is_drive_or_root_path(&real.to_string_lossy())
            {
                return Err(format!(
                    "符号链接指向受保护系统路径 ({})，已拒绝覆写",
                    real.display()
                ));
            }
            if !real.is_file() {
                return Err(format!(
                    "符号链接目标不是常规文件 ({}): {}",
                    target_file.display(),
                    real.display()
                ));
            }
            real
        }
        Ok(m) if m.is_dir() => {
            return Err(format!(
                "单文件替换目标不能是目录: {}",
                target_file.display()
            ));
        }
        _ => target_file.to_path_buf(),
    };

    if let Some(parent) = resolved.parent() {
        let ps = parent.to_string_lossy();
        if crate::scanner::scan_dirs::is_protected_system_scan_dir(&ps)
            || crate::scanner::scan_dirs::is_drive_or_root_path(&ps)
        {
            return Err(format!(
                "拒绝向受保护系统目录写入文件: {}",
                parent.display()
            ));
        }
    }

    Ok(resolved)
}

pub(crate) fn atomic_swap_file_with<F>(
    new_binary_src: &Path,
    target_file: &Path,
    mut rename_fn: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if !new_binary_src.is_file() {
        return Err(format!(
            "待替换的二进制文件不存在: {}",
            new_binary_src.display()
        ));
    }
    let resolved_target = resolve_safe_file_target(target_file)?;
    let parent = resolved_target
        .parent()
        .ok_or_else(|| format!("目标文件缺少父目录: {}", resolved_target.display()))?;
    preflight_parent_writable(parent)?;

    let stage_path = sibling_temp_file(&resolved_target, "stage")?;
    let mut stage_guard = TempFileGuard::new(stage_path);

    {
        let mut src = std::fs::File::open(new_binary_src)
            .map_err(|e| format!("打开新二进制文件失败 ({}): {}", new_binary_src.display(), e))?;
        let mut dst = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(stage_guard.path())
            .map_err(|e| format!("创建同级暂存文件失败: {}", e))?;
        io::copy(&mut src, &mut dst).map_err(|e| format!("写入同级暂存文件失败: {}", e))?;
        dst.sync_all()
            .map_err(|e| format!("同步暂存文件落盘失败: {}", e))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&resolved_target)
            .map(|m| m.permissions().mode() | 0o755)
            .unwrap_or(0o755);
        std::fs::set_permissions(stage_guard.path(), std::fs::Permissions::from_mode(mode))
            .map_err(|e| format!("设置可执行权限失败: {}", e))?;
    }

    if cfg!(target_os = "windows") {
        let existed = resolved_target.exists();
        let bak_path = if existed {
            let bak = sibling_temp_file(&resolved_target, "bak")?;
            rename_file_with_retry(&resolved_target, &bak, &mut rename_fn).map_err(|e| {
                if is_lock_error(&e) {
                    format!(
                        "无法替换目标文件（可能应用正在运行或文件被占用）({})，请关闭应用后重试: {}",
                        resolved_target.display(),
                        e
                    )
                } else {
                    format!(
                        "备份旧版目标文件失败 ({}): {}",
                        resolved_target.display(),
                        e
                    )
                }
            })?;
            Some(bak)
        } else {
            None
        };

        if let Err(swap_err) =
            rename_file_with_retry(stage_guard.path(), &resolved_target, &mut rename_fn)
        {
            if let Some(ref bak) = bak_path {
                return match rename_file_with_retry(bak, &resolved_target, &mut rename_fn) {
                    Ok(()) => Err(format!(
                        "切换新版本文件失败，已回滚恢复旧版本 ({}): {}",
                        resolved_target.display(),
                        swap_err
                    )),
                    Err(restore_err) => Err(format!(
                        "切换新版本文件失败 ({})，且回滚恢复失败 ({})；旧版保留在 {}",
                        swap_err,
                        restore_err,
                        bak.display()
                    )),
                };
            }
            return Err(format!(
                "写入目标文件失败 ({}): {}",
                resolved_target.display(),
                swap_err
            ));
        }

        stage_guard.disarm();
        if let Some(bak) = bak_path {
            let _ = std::fs::remove_file(bak);
        }
    } else {
        rename_file_with_retry(stage_guard.path(), &resolved_target, &mut rename_fn).map_err(
            |e| {
                format!(
                    "原子替换目标文件失败 ({}): {}",
                    resolved_target.display(),
                    e
                )
            },
        )?;
        stage_guard.disarm();
    }

    Ok(resolved_target)
}

/// 跨平台单文件原子替换（保持精确文件名，带权限预检、软链守卫与失败回滚）。
pub fn atomic_swap_file(new_binary_src: &Path, target_file: &Path) -> Result<PathBuf, String> {
    atomic_swap_file_with(new_binary_src, target_file, |from, to| {
        std::fs::rename(from, to)
    })
}

fn collect_staging_files_and_check_deps(
    cur: &Path,
    files: &mut Vec<PathBuf>,
) -> Result<(), String> {
    const MULTI_DEP_ERR: &str = "最新归档包含多个运行依赖文件，无法直接覆盖共享目录中的单文件程序；请在应用详情页选择单文件资产或独立目录安装";
    let entries = std::fs::read_dir(cur)
        .map_err(|e| format!("读取暂存目录失败 ({}): {}", cur.display(), e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if p.is_dir() {
            if matches!(
                name.as_str(),
                "resources" | "locales" | "lib" | "libexec" | "frameworks"
            ) {
                return Err(MULTI_DEP_ERR.to_string());
            }
            collect_staging_files_and_check_deps(&p, files)?;
        } else if p.is_file() {
            let is_runtime_dep = name.ends_with(".dll")
                || name.ends_with(".so")
                || name.contains(".so.")
                || name.ends_with(".dylib")
                || name.ends_with(".pak")
                || name.ends_with(".asar")
                || name.ends_with(".node")
                || name.ends_with(".pyd");
            if is_runtime_dep {
                return Err(MULTI_DEP_ERR.to_string());
            }
            files.push(p);
        }
    }
    Ok(())
}

fn is_non_binary_doc_or_meta(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "readme"
            | "readme.md"
            | "readme.txt"
            | "license"
            | "license.md"
            | "license.txt"
            | "licence"
            | "changelog"
            | "changelog.md"
            | "copying"
            | "notice"
            | "authors"
    ) {
        return true;
    }
    const DOC_EXTS: &[&str] = &[
        ".md", ".txt", ".1", ".5", ".man", ".fish", ".zsh", ".bash", ".ps1", ".json", ".yaml",
        ".yml", ".toml", ".sha256", ".sig",
    ];
    DOC_EXTS.iter().any(|ext| lower.ends_with(ext))
}

fn pick_matching_binary(
    files: &[PathBuf],
    target_file: &Path,
    app_hints: &[&str],
) -> Result<PathBuf, String> {
    let candidates: Vec<&PathBuf> = files
        .iter()
        .filter(|p| !is_non_binary_doc_or_meta(p))
        .collect();

    if let Some(target_name) = target_file.file_name().and_then(|s| s.to_str()) {
        if let Some(hit) = candidates.iter().find(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        }) {
            return Ok((*hit).clone());
        }

        let target_clean = clean_portable_binary_name(target_name).to_ascii_lowercase();
        let target_stem = target_clean
            .strip_suffix(".exe")
            .unwrap_or(&target_clean)
            .to_string();
        if let Some(hit) = candidates.iter().find(|p| {
            p.file_name().and_then(|s| s.to_str()).is_some_and(|n| {
                let clean = clean_portable_binary_name(n).to_ascii_lowercase();
                let stem = clean.strip_suffix(".exe").unwrap_or(&clean);
                clean == target_clean || stem == target_stem
            })
        }) {
            return Ok((*hit).clone());
        }
    }

    for hint in app_hints {
        let h_lower = hint.trim().to_ascii_lowercase();
        if h_lower.is_empty() {
            continue;
        }
        if let Some(hit) = candidates.iter().find(|p| {
            p.file_name().and_then(|s| s.to_str()).is_some_and(|n| {
                let clean = clean_portable_binary_name(n).to_ascii_lowercase();
                let stem = clean.strip_suffix(".exe").unwrap_or(&clean);
                stem == h_lower
            })
        }) {
            return Ok((*hit).clone());
        }
    }

    if candidates.len() == 1 {
        return Ok(candidates[0].clone());
    }

    Err(format!(
        "无法在归档中唯一定位匹配 {} 的主程序二进制（候选数: {}）",
        target_file.display(),
        candidates.len()
    ))
}

/// 从 ZIP / Tarball 中提取唯一匹配主程序并原子替换共享目录中的单文件（绝不掉落 README 等杂项到共享目录）。
pub fn extract_single_binary_for_inplace(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_file: &Path,
    app_hints: &[&str],
) -> Result<PathBuf, String> {
    let nonce = FILE_STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    let staging_root = std::env::temp_dir().join(format!(
        "yezi-single-extract-{}-{}",
        std::process::id(),
        nonce
    ));
    let guard = StagingDirGuard::new(staging_root);
    let (promote_dir, _) = unpack_archive_to_staging(archive_path, archive_kind, guard.path())?;

    let mut extracted_files = Vec::new();
    collect_staging_files_and_check_deps(&promote_dir, &mut extracted_files)?;

    let matched = pick_matching_binary(&extracted_files, target_file, app_hints)?;
    atomic_swap_file(&matched, target_file)
}

struct OverlayLedger {
    backed_up: Vec<(PathBuf, PathBuf)>,
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
}

impl OverlayLedger {
    fn new() -> Self {
        Self {
            backed_up: Vec::new(),
            created_files: Vec::new(),
            created_dirs: Vec::new(),
        }
    }

    fn rollback<F>(&self, move_fn: &mut F)
    where
        F: FnMut(&Path, &Path) -> io::Result<()>,
    {
        for f in self.created_files.iter().rev() {
            let _ = std::fs::remove_file(f);
        }
        for (orig_dest, bak_path) in self.backed_up.iter().rev() {
            if let Some(p) = orig_dest.parent() {
                let _ = std::fs::create_dir_all(p);
            }
            let _ = move_fn(bak_path, orig_dest);
        }
        for d in self.created_dirs.iter().rev() {
            let _ = std::fs::remove_dir(d);
        }
    }
}

fn collect_relative_paths(root: &Path, cur: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(cur)
        .map_err(|e| format!("读取解压目录失败 ({}): {}", cur.display(), e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_relative_paths(root, &p, out)?;
        } else if p.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
    Ok(())
}

pub(crate) fn overlay_external_dedicated_dir_with<F>(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_dir: &Path,
    mut move_fn: F,
) -> Result<PathBuf, String>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let raw = target_dir.to_string_lossy();
    if paths::is_windows_network_path(&raw) {
        return Err(format!(
            "拒绝写入网络共享路径 (UNC): {}",
            target_dir.display()
        ));
    }
    let meta = std::fs::symlink_metadata(target_dir)
        .map_err(|e| format!("目标目录不存在或无法访问 ({}): {}", target_dir.display(), e))?;
    if !meta.file_type().is_dir() {
        return Err(format!(
            "目标不是有效真实目录（禁止软链或文件）: {}",
            target_dir.display()
        ));
    }

    let dir_token = target_dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let app_tokens = if dir_token.is_empty() {
        Vec::new()
    } else {
        vec![dir_token]
    };
    if plan::is_shared_or_protected_dir(
        target_dir,
        if cfg!(target_os = "windows") {
            DetectedOs::Windows
        } else if cfg!(target_os = "macos") {
            DetectedOs::MacOS
        } else {
            DetectedOs::Linux
        },
        &[],
        &app_tokens,
    ) {
        return Err(format!(
            "目标目录属于共享或受保护路径，已拒绝目录覆盖更新: {}",
            target_dir.display()
        ));
    }
    preflight_parent_writable(target_dir)?;

    let staging_root = sibling_temp_dir(target_dir, "stage")?;
    let staging_guard = StagingDirGuard::new(staging_root);
    let (promote_dir, _) =
        unpack_archive_to_staging(archive_path, archive_kind, staging_guard.path())?;

    let backup_root = sibling_temp_dir(target_dir, "bak")?;
    std::fs::create_dir_all(&backup_root)
        .map_err(|e| format!("创建同级备份目录失败 ({}): {}", backup_root.display(), e))?;
    let backup_guard = StagingDirGuard::new(backup_root);

    let mut rel_files = Vec::new();
    collect_relative_paths(&promote_dir, &promote_dir, &mut rel_files)?;
    rel_files.sort();

    let mut ledger = OverlayLedger::new();
    for rel in rel_files {
        let src_file = promote_dir.join(&rel);
        let dest_file = target_dir.join(&rel);
        if let Some(parent) = dest_file.parent() {
            if let Err(e) = create_dir_all_tracked(parent, &mut ledger.created_dirs) {
                ledger.rollback(&mut move_fn);
                return Err(format!("创建子目录失败 ({}): {}", parent.display(), e));
            }
        }

        if dest_file.exists() || std::fs::symlink_metadata(&dest_file).is_ok() {
            let bak_file = backup_guard.path().join(&rel);
            if let Some(bp) = bak_file.parent() {
                if let Err(e) = std::fs::create_dir_all(bp) {
                    ledger.rollback(&mut move_fn);
                    return Err(format!("创建备份子目录失败: {}", e));
                }
            }
            if let Err(e) = rename_dir_with_retry_using(&dest_file, &bak_file, &mut move_fn) {
                ledger.rollback(&mut move_fn);
                return Err(format!(
                    "覆盖旧文件失败（可能应用正在运行或文件被占用）({}): {}",
                    dest_file.display(),
                    e
                ));
            }
            ledger.backed_up.push((dest_file.clone(), bak_file));
        }

        if let Err(e) = rename_dir_with_retry_using(&src_file, &dest_file, &mut move_fn) {
            ledger.rollback(&mut move_fn);
            return Err(format!(
                "提交新版本文件失败 ({})，已回滚还原所有文件: {}",
                dest_file.display(),
                e
            ));
        }
        ledger.created_files.push(dest_file);
    }

    // 成功：StagingDirGuard 与 backup_guard 析构自动清理临时/备份目录；未在新归档中的用户文件原封不动保留。
    let _ = rename_dir_with_retry;
    Ok(target_dir.to_path_buf())
}

fn rename_dir_with_retry_using<F>(from: &Path, to: &Path, rename_fn: &mut F) -> io::Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let mut last_err: Option<io::Error> = None;
    for attempt in 0..5 {
        match rename_fn(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let transient = cfg!(target_os = "windows") && is_lock_error(&e);
                last_err = Some(e);
                if !transient || attempt == 4 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("rename failed")))
}

/// 外部专属目录安全覆盖更新（暂存解压 -> 账本式替换 + 备份 -> 失败完整回滚 -> 绝不删除未知用户文件）。
pub fn overlay_external_dedicated_dir(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_dir: &Path,
) -> Result<PathBuf, String> {
    overlay_external_dedicated_dir_with(archive_path, archive_kind, target_dir, |from, to| {
        std::fs::rename(from, to)
    })
}

#[cfg(test)]
#[path = "inplace_tests.rs"]
mod tests;
