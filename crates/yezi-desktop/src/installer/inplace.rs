use super::paths;
use super::plan;
use super::portable::{is_windows_lock_error, rename_with_retry_using};
use super::AssetKind;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use yezi_assets::TargetHost;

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

/// 校验本地目标路径合法性：拒绝空路径、控制字符及 Windows UNC 网络路径。
fn validate_safe_local_path(path: &Path) -> Result<(), String> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return Err("目标路径不能为空".to_string());
    }
    if raw.chars().any(|c| c.is_control()) {
        return Err(format!("目标路径包含非法控制字符: {}", path.display()));
    }
    if paths::is_windows_network_path(&raw) {
        return Err(format!("拒绝写入网络共享路径 (UNC): {}", path.display()));
    }
    Ok(())
}

/// An executable must work from its final mount, not just its download folder.
pub(super) fn executable_destination(dir: &Path, host: TargetHost) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    if host.os == yezi_assets::DetectedOs::Linux {
        use rustix::fs::{accessat, statvfs, Access, AtFlags, StatVfsMountFlags, CWD};
        validate_safe_local_path(dir)?;
        let mut existing = dir;
        loop {
            match std::fs::symlink_metadata(existing) {
                Ok(m) if m.is_dir() => break,
                Ok(_) => return Err("安装目录不是常规目录，请另选位置".into()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    existing = existing.parent().ok_or("无法核实安装目录所在位置")?;
                }
                Err(e) => return Err(format!("无法核实安装目录权限，请另选位置：{e}")),
            }
        }
        let mount = statvfs(existing).map_err(|e| format!("无法核实安装目录所在挂载点：{e}"))?;
        if mount.f_flag.contains(StatVfsMountFlags::NOEXEC) {
            return Err(
                "此挂载点禁止执行程序（noexec），请另选可执行的安装位置；不影响仅下载".into(),
            );
        }
        if mount.f_flag.contains(StatVfsMountFlags::RDONLY) {
            return Err("安装目录位于只读挂载点，请另选可写的安装位置；不影响仅下载".into());
        }
        if accessat(
            CWD,
            existing,
            Access::WRITE_OK | Access::EXEC_OK,
            AtFlags::EACCESS,
        )
        .is_err()
        {
            return Err("安装位置没有写入或目录进入权限，请另选位置；不影响仅下载".into());
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (dir, host);
    Ok(())
}

/// 预检目标父目录是否位于安全本地路径且当前进程拥有写权限。
pub fn preflight_parent_writable(parent_dir: &Path) -> Result<(), String> {
    validate_safe_local_path(parent_dir)?;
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
    validate_safe_local_path(target_file)?;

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
            if yezi_scanner::scan_dirs::is_protected_system_scan_dir(&real.to_string_lossy())
                || yezi_scanner::scan_dirs::is_drive_or_root_path(&real.to_string_lossy())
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
        if yezi_scanner::scan_dirs::is_protected_system_scan_dir(&ps)
            || yezi_scanner::scan_dirs::is_drive_or_root_path(&ps)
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
            rename_with_retry_using(&resolved_target, &bak, &mut rename_fn).map_err(|e| {
                if is_windows_lock_error(&e) {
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
            rename_with_retry_using(stage_guard.path(), &resolved_target, &mut rename_fn)
        {
            if let Some(ref bak) = bak_path {
                return match rename_with_retry_using(bak, &resolved_target, &mut rename_fn) {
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
        rename_with_retry_using(stage_guard.path(), &resolved_target, &mut rename_fn).map_err(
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

pub(super) fn is_document(path: &Path) -> bool {
    let lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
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
    )
}

#[cfg(test)]
fn extract_single_binary_for_inplace(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_file: &Path,
    _app_hints: &[&str],
) -> Result<PathBuf, String> {
    let stage = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = super::portable::unpack_single(archive_path, archive_kind, stage.path())?;
    let image = super::single_file::archive_entry(&root, &mut Vec::new())?
        .ok_or("归档包含多个运行依赖文件")?;
    atomic_swap_file(&image, target_file)
}

/// Externally installed directories convey no ownership of their other files.
/// Only an independently identified main program may be replaced.
#[allow(clippy::too_many_arguments)]
pub(super) fn overlay_external_dedicated_dir_for_app(
    archive_path: &Path,
    archive_kind: &AssetKind,
    target_dir: &Path,
    extra_tokens: &[&str],
    entry: &Path,
    expected: &str,
    host: TargetHost,
    journal: &super::review::Previous,
) -> Result<PathBuf, String> {
    executable_destination(target_dir, host)?;
    executable_destination(entry.parent().ok_or("原程序缺少目录")?, host)?;
    overlay_external(
        archive_path,
        archive_kind,
        Overlay {
            target_dir,
            extra_tokens,
            entry,
            expected,
            host,
        },
        super::single_file::validate_bundled_binary,
        |backup| journal.prepare(backup),
        protected_move,
    )
}

struct Overlay<'a> {
    target_dir: &'a Path,
    extra_tokens: &'a [&'a str],
    entry: &'a Path,
    expected: &'a str,
    host: TargetHost,
}

struct NewFile {
    staged: PathBuf,
    live: PathBuf,
    proof: String,
}

fn protected_move(src: &Path, dst: &Path, expected: &str) -> Result<(), String> {
    super::protected::relocate(src, dst, expected).map_err(|e| e.to_string())
}

fn collect_overlay_files(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let rel = path.strip_prefix(root).map_err(|e| e.to_string())?;
        if !entry
            .file_name()
            .to_str()
            .filter(|n| !n.to_ascii_lowercase().starts_with(".yezi-"))
            .is_some_and(super::single_file::safe_component)
        {
            return Err(format!("归档含无效或保留文件名：{}", rel.display()));
        }
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            super::single_file::checked_dir(&path)?;
            collect_overlay_files(root, &path, out)?;
        } else if ty.is_file() {
            out.push(rel.to_owned());
        } else {
            return Err(format!("归档含非普通对象：{}", rel.display()));
        }
    }
    Ok(())
}

fn absent_file(path: &Path) -> Result<(), String> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("无法核实目标 {}：{e}", path.display())),
        Ok(_) => Err(format!("归档路径冲突，未覆盖用户文件：{}", path.display())),
    }
}

fn verify_main(path: &Path, expected: &str) -> Result<(), String> {
    if super::single_file::proof(path)? != expected {
        return Err("外部安装的主程序已变化，请重新核对".into());
    }
    Ok(())
}

fn overlay_external(
    archive_path: &Path,
    archive_kind: &AssetKind,
    options: Overlay<'_>,
    validate: fn(&Path, &Path, TargetHost) -> Result<(), String>,
    prepare: impl FnOnce(&Path) -> Result<(), String>,
    mut relocate: impl FnMut(&Path, &Path, &str) -> Result<(), String>,
) -> Result<PathBuf, String> {
    use super::single_file::{checked_dir, proof};
    let Overlay {
        target_dir,
        extra_tokens,
        entry,
        expected,
        host,
    } = options;
    checked_dir(target_dir)?;
    let parent = target_dir.parent().ok_or("目标缺少父目录")?;
    checked_dir(parent)?;
    let main_rel = entry
        .strip_prefix(target_dir)
        .map_err(|_| "已核准的主程序不在目录内")?;
    if main_rel.as_os_str().is_empty()
        || !entry.is_absolute()
        || expected.is_empty()
        || main_rel
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err("没有可靠的外部主程序凭据".into());
    }
    let mut app_tokens = Vec::new();
    for raw in target_dir
        .file_name()
        .and_then(|s| s.to_str())
        .into_iter()
        .chain(extra_tokens.iter().copied())
    {
        let tok = plan::normalize_token(raw);
        if !tok.is_empty() && !app_tokens.contains(&tok) {
            app_tokens.push(tok);
        }
    }
    if plan::is_shared_or_protected_dir(target_dir, host.os, &[], &app_tokens) {
        return Err("目标属于共享或受保护路径，拒绝覆盖更新".into());
    }
    verify_main(entry, expected)?;

    let stage = crate::installer::protected::private_builder()
        .prefix(".yezi-overlay-stage-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    // Strict extraction rejects links, duplicate paths and omitted entries.
    let staged = super::portable::unpack_single(archive_path, archive_kind, stage.path())?;
    let mut rels = Vec::new();
    collect_overlay_files(&staged, &staged, &mut rels)?;
    rels.sort();
    let mut others = Vec::new();
    let mut main = None;
    for rel in rels {
        let dest = target_dir.join(&rel);
        // Refuse a symlink, reparse point, or a missing parent. There is no
        // authority to create or remove subdirectories in this external tree.
        checked_dir(dest.parent().ok_or("归档路径无有效父目录")?)?;
        let src = staged.join(&rel);
        let checked = proof(&src)?;
        if rel == main_rel {
            validate(&src, &staged, host)?;
            verify_main(&src, &checked)?;
            main = Some(NewFile {
                staged: src,
                live: dest,
                proof: checked,
            });
        } else {
            absent_file(&dest)?;
            others.push(NewFile {
                staged: src,
                live: dest,
                proof: checked,
            });
        }
    }
    let main = main.ok_or("归档没有与原位置一致的主程序，未覆盖")?;
    verify_main(entry, expected)?;
    let recovery = crate::installer::protected::private_builder()
        .prefix(".yezi-overlay-recovery-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?
        .keep();
    let backup = recovery.join("previous-program");
    if let Err(err) = prepare(&backup) {
        let _ = std::fs::remove_dir(recovery);
        return Err(err);
    }
    let mut attempted = Vec::new();
    let mut retired = false;
    let execute = (|| -> Result<(), String> {
        // Keep the old program live until all additions can be placed. At any
        // step the protected primitive refuses to overwrite a late arrival.
        for file in &others {
            attempted.push(file);
            relocate(&file.staged, &file.live, &file.proof)?;
        }
        retired = true;
        relocate(entry, &backup, expected)?;
        attempted.push(&main);
        relocate(&main.staged, &main.live, &main.proof)?;
        verify_main(entry, &main.proof)
    })();
    if let Err(err) = execute {
        let mut restored = true;
        for file in attempted.into_iter().rev() {
            // Never delete by path. After a partially reported move, restore
            // only the file whose identity is still exactly ours.
            if proof(&file.live).as_deref() == Ok(file.proof.as_str()) {
                restored &= relocate(&file.live, &file.staged, &file.proof).is_ok();
            } else if proof(&file.staged).as_deref() != Ok(file.proof.as_str()) {
                restored = false;
            }
        }
        if retired {
            if proof(&backup).as_deref() == Ok(expected) {
                restored &= relocate(&backup, entry, expected).is_ok();
            } else {
                restored &= verify_main(entry, expected).is_ok();
            }
        }
        if restored {
            let _ = std::fs::remove_dir(recovery);
            return Err(format!("更新失败，已回滚本次文件：{err}"));
        }
        return Err(format!(
            "更新未完成，未覆盖冲突项；请核对目标及恢复位置 {}：{err}",
            backup.display()
        ));
    }
    Ok(backup)
}

#[cfg(test)]
#[path = "inplace_tests.rs"]
mod tests;
