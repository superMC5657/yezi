use super::InstallOutcome;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static STAGE_NONCE: AtomicU64 = AtomicU64::new(0);

/// 在目标目录同级构造唯一临时目录路径（同卷保障原子 `rename`）。
fn sibling_temp_dir(dest_dir: &Path, tag: &str) -> Result<PathBuf, String> {
    let parent = dest_dir
        .parent()
        .ok_or_else(|| format!("目标便携目录缺少父目录: {}", dest_dir.display()))?;
    let base_name = dest_dir
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("app");
    let nonce = STAGE_NONCE.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(
        ".{}.yezi-{}-{}-{}",
        base_name,
        tag,
        std::process::id(),
        nonce
    )))
}

/// 暂存目录 RAII 守卫：未转正前任何错误返回或 panic 均自动清理，避免残留半成品目录。
struct StagingDirGuard(Option<PathBuf>);

impl StagingDirGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            if p.exists() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }
}

/// 同卷目录重命名（Windows 下短暂文件索引占用时有界重试）。
fn rename_dir_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut last_err: Option<io::Error> = None;
    for attempt in 0..5 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let transient = cfg!(target_os = "windows")
                    && (e.kind() == io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(5 | 32)));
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

/// 原子替换目录：
/// - 首次安装直接 `rename(source -> dest)`；
/// - 覆盖升级先 `rename(dest -> .bak)`，再 `rename(source -> dest)`，任一步失败立即恢复 `.bak`，
///   确保升级中断绝不破坏既有可用版本。
fn atomic_swap_dir_with<F>(
    source_dir: &Path,
    dest_dir: &Path,
    mut rename_fn: F,
) -> Result<(), String>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    if !dest_dir.exists() {
        rename_fn(source_dir, dest_dir).map_err(|e| {
            format!(
                "提交解压目录失败 ({} -> {}): {}",
                source_dir.display(),
                dest_dir.display(),
                e
            )
        })?;
        return Ok(());
    }

    let backup_dir = sibling_temp_dir(dest_dir, "bak")?;
    rename_fn(dest_dir, &backup_dir).map_err(|e| {
        format!(
            "无法替换已存在的旧版本目录（可能应用正在运行或文件被占用）({}): {}",
            dest_dir.display(),
            e
        )
    })?;

    if let Err(swap_err) = rename_fn(source_dir, dest_dir) {
        return match rename_fn(&backup_dir, dest_dir) {
            Ok(()) => Err(format!(
                "切换新版本目录失败，已恢复旧版本 ({}): {}",
                dest_dir.display(),
                swap_err
            )),
            Err(restore_err) => Err(format!(
                "切换新版本目录失败 ({})，且恢复旧版本失败 ({})；旧版本备份保留在 {}",
                swap_err,
                restore_err,
                backup_dir.display()
            )),
        };
    }

    let _ = std::fs::remove_dir_all(&backup_dir);
    Ok(())
}

fn atomic_swap_dir(source_dir: &Path, dest_dir: &Path) -> Result<(), String> {
    atomic_swap_dir_with(source_dir, dest_dir, rename_dir_with_retry)
}

/// 若暂存目录仅含唯一顶层真实目录（非软链、且无并列顶层文件/目录），返回该单根目录以便剥离；
/// 多根结构（如 `bin/`、`lib/`、`etc/`）或含顶层文件时返回 `None`，完整保留原目录结构。
fn single_top_level_dir(staging_dir: &Path) -> Option<PathBuf> {
    let mut entries = std::fs::read_dir(staging_dir).ok()?;
    let first = entries.next()?.ok()?.path();
    if entries.next().is_some() {
        return None;
    }
    let is_real_dir = std::fs::symlink_metadata(&first)
        .map(|m| m.file_type().is_dir())
        .unwrap_or(false);
    is_real_dir.then_some(first)
}

/// 便携版桌面快捷方式命名：优先应用展示名，缺失或空白时回退规范 `app_id`。
pub(crate) fn portable_shortcut_label<'a>(app_name: Option<&'a str>, app_id: &'a str) -> &'a str {
    match app_name {
        Some(name) if !name.trim().is_empty() => name,
        _ => app_id,
    }
}

/// 解压防护上限：累计未压缩字节与条目数，zip/tar 炸弹防磁盘耗尽。
/// 8 GiB 覆盖现存最大便携应用解压体积；条目 65536 远超正常发行包。
#[derive(Debug, Clone, Copy)]
struct ExtractLimits {
    max_total_bytes: u64,
    max_entries: usize,
}

const DEFAULT_EXTRACT_LIMITS: ExtractLimits = ExtractLimits {
    max_total_bytes: 8 * 1024 * 1024 * 1024,
    max_entries: 65_536,
};

/// 解压配额判定（纯函数）：条目数或累计字节数超限即报错，由调用方回滚后中止。
fn check_extract_quota(
    limits: ExtractLimits,
    total_bytes: u64,
    add_bytes: u64,
    entries: usize,
) -> Result<(), String> {
    if entries > limits.max_entries {
        return Err(format!(
            "条目数 {} 超过上限 {}，疑似归档炸弹",
            entries, limits.max_entries
        ));
    }
    let projected = total_bytes.saturating_add(add_bytes);
    if projected > limits.max_total_bytes {
        return Err(format!(
            "累计解压体积超过 {} 字节上限，疑似归档炸弹",
            limits.max_total_bytes
        ));
    }
    Ok(())
}

/// 回滚：删除本次解压新建的文件，再按创建顺序的逆序删除本次新建的空目录
/// （`remove_dir` 仅删空目录，故 app_dir 既有内容与旧版本文件不受影响，可重试安装）。
fn rollback_extracted(written: &[PathBuf], created_dirs: &[PathBuf]) {
    for p in written {
        let _ = std::fs::remove_file(p);
    }
    for d in created_dirs.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
}

/// 创建 `dir` 及其缺失祖先，并按自顶向下顺序记录新建的目录（回滚逆序删除即最深层优先）。
/// 中途失败时已建出的那部分祖先同样记录，供回滚清除。
fn create_dir_all_tracked(dir: &Path, created: &mut Vec<PathBuf>) -> io::Result<()> {
    if dir.exists() {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut cur = Some(dir);
    while let Some(p) = cur {
        if p.exists() {
            break;
        }
        missing.push(p.to_path_buf());
        cur = p.parent();
    }
    missing.reverse();
    let res = std::fs::create_dir_all(dir);
    created.extend(missing.into_iter().filter(|p| p.is_dir()));
    res
}

/// 解压读写缓冲：归档源与落盘文件均经缓冲，减少小块系统调用。
const EXTRACT_IO_BUF: usize = 64 * 1024;

fn open_buffered(path: &Path) -> Result<io::BufReader<File>, String> {
    File::open(path)
        .map(|f| io::BufReader::with_capacity(EXTRACT_IO_BUF, f))
        .map_err(|e| e.to_string())
}

/// 按剩余配额截断拷贝：最多读取 `remaining + 1` 字节，读到第 `remaining + 1` 字节即判定超限。
/// 归档头声明大小可谎报，实际落盘字节必须在拷贝过程中硬限，而非写完再复核。
fn copy_capped<R: Read + ?Sized, W: Write>(
    reader: &mut R,
    writer: &mut W,
    remaining: u64,
    limits: ExtractLimits,
) -> Result<u64, String> {
    let mut capped = reader.take(remaining.saturating_add(1));
    let n = io::copy(&mut capped, writer).map_err(|e| format!("写入解压文件失败: {}", e))?;
    if n > remaining {
        return Err(format!(
            "实际解压体积超过 {} 字节上限（归档头声明大小不可信），疑似归档炸弹",
            limits.max_total_bytes
        ));
    }
    Ok(n)
}

/// 单次解压的落盘账本：本次新建的文件 / 目录、累计字节与条目数。
/// 解压体返回 `Err` 时由调用方统一 `rollback`，任何错误路径都不残留半成品。
struct ExtractTracker {
    limits: ExtractLimits,
    written: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    total_bytes: u64,
    entries: usize,
}

impl ExtractTracker {
    fn new(limits: ExtractLimits) -> Self {
        Self {
            limits,
            written: Vec::new(),
            created_dirs: Vec::new(),
            total_bytes: 0,
            entries: 0,
        }
    }

    /// 每个归档条目（含目录、软链、被跳过的条目）都计数，海量空条目同样受限。
    fn count_entry(&mut self) -> Result<(), String> {
        self.entries += 1;
        check_extract_quota(self.limits, self.total_bytes, 0, self.entries)
    }

    fn create_dir(&mut self, dir: &Path) -> Result<(), String> {
        create_dir_all_tracked(dir, &mut self.created_dirs)
            .map_err(|e| format!("创建目录失败 ({}): {}", dir.display(), e))
    }

    /// 写出一个常规文件：声明大小预检 → 建父目录 → 建文件（立即登记）→ 按剩余配额截断拷贝。
    fn write_file<R: Read + ?Sized>(
        &mut self,
        reader: &mut R,
        outpath: &Path,
        declared: u64,
    ) -> Result<(), String> {
        check_extract_quota(self.limits, self.total_bytes, declared, self.entries)?;
        if let Some(parent) = outpath.parent() {
            self.create_dir(parent)?;
        }
        let outfile = File::create(outpath)
            .map_err(|e| format!("创建文件失败 ({}): {}", outpath.display(), e))?;
        self.written.push(outpath.to_path_buf());
        let mut outfile = io::BufWriter::with_capacity(EXTRACT_IO_BUF, outfile);
        let remaining = self.limits.max_total_bytes.saturating_sub(self.total_bytes);
        let n = copy_capped(reader, &mut outfile, remaining, self.limits)?;
        outfile
            .flush()
            .map_err(|e| format!("写入解压文件失败: {}", e))?;
        self.total_bytes += n;
        Ok(())
    }

    fn rollback(&self) {
        rollback_extracted(&self.written, &self.created_dirs);
    }
}

fn abort_message(reason: &str) -> String {
    format!("解压中止：{}，已回滚本次解压内容", reason)
}

/// 主程序嗅探：首个 .exe 即视为主程序（Windows 快捷方式用）。
fn note_main_exe(main_exe: &mut Option<PathBuf>, outpath: &Path) {
    if main_exe.is_none() && outpath.extension().and_then(|ext| ext.to_str()) == Some("exe") {
        *main_exe = Some(outpath.to_path_buf());
    }
}

/// 便携 ZIP 解压安装体（跨平台；默认以 `app_id` 为快捷方式名）。
#[cfg(test)]
pub fn install_portable_zip(
    installer_path: &Path,
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    install_portable_zip_with_name(installer_path, app_id, None, custom_portable_dir)
}

/// 便携 ZIP 解压安装体（带展示名，供桌面快捷方式统一命名）。
pub fn install_portable_zip_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(app_id, custom_portable_dir);
    install_portable_zip_into(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
    )
}

/// 便携安装统一暂存事务：创建父目录与 `StagingDirGuard`，调用 `populate(&staging_dir)` 写入内容并返回
/// `(promote_dir, staged_main_exe)`，再原子提交至 `app_dir`（失败自动保留旧版）并在 Windows 上按需建快捷方式。
fn commit_portable_staging<F>(
    app_dir: &Path,
    shortcut_label: &str,
    success_prefix: &str,
    populate: F,
) -> Result<InstallOutcome, String>
where
    F: FnOnce(&Path) -> Result<(PathBuf, Option<PathBuf>), String>,
{
    if let Some(parent) = app_dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建便携父目录失败 ({}): {}", parent.display(), e))?;
    }
    let staging_path = sibling_temp_dir(app_dir, "stage")?;
    let mut staging_guard = StagingDirGuard::new(staging_path);
    let staging_dir = staging_guard.path().to_path_buf();

    let (promote_dir, staged_main_exe) = populate(&staging_dir)?;

    atomic_swap_dir(&promote_dir, app_dir)?;
    if promote_dir == staging_dir {
        staging_guard.disarm();
    }
    // tarball 剥离唯一顶层目录时 promote_dir 是 staging_dir 的子目录，此时 staging_guard 析构会清理空壳外层暂存目录；
    // ZIP 与单文件二进制的 promote_dir 即 staging_dir，已被换入 app_dir，无需再清理。

    let main_exe = staged_main_exe.and_then(|p| {
        p.strip_prefix(&promote_dir)
            .ok()
            .map(|rel| app_dir.join(rel))
    });

    #[cfg(target_os = "windows")]
    if let Some(ref exe) = main_exe {
        crate::installer::paths::create_desktop_shortcut(shortcut_label, exe);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (&main_exe, shortcut_label);

    Ok(InstallOutcome::Installed(format!(
        "{}: {:?}",
        success_prefix, app_dir
    )))
}

fn install_portable_zip_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
    limits: ExtractLimits,
) -> Result<InstallOutcome, String> {
    let file = open_buffered(installer_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        format!(
            "打开 ZIP 归档失败 (文件: {}): {}。仅支持 .zip 格式，不支持 .7z",
            installer_path.display(),
            e
        )
    })?;

    commit_portable_staging(
        app_dir,
        shortcut_label,
        "已解压至便携目录",
        |staging_dir| {
            let mut tracker = ExtractTracker::new(limits);
            let main_exe =
                unpack_zip_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
                    tracker.rollback();
                    abort_message(&reason)
                })?;
            Ok((staging_dir.to_path_buf(), main_exe))
        },
    )
}

fn unpack_zip_entries<R: Read + io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    app_dir: &Path,
    tracker: &mut ExtractTracker,
) -> Result<Option<PathBuf>, String> {
    tracker.create_dir(app_dir)?;
    let mut main_exe: Option<PathBuf> = None;
    for i in 0..archive.len() {
        tracker.count_entry()?;
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("读取 ZIP 条目 #{} 失败: {}", i, e))?;
        // 软链条目一律跳过：解出的链接可指向 app_dir 之外，后续写入将越界。
        if file.is_symlink() {
            continue;
        }
        if is_unsafe_archive_path(Path::new(file.name())) {
            continue;
        }
        let outpath = match file.enclosed_name() {
            Some(path) => app_dir.join(path),
            None => continue,
        };
        if file.is_dir() {
            tracker.create_dir(&outpath)?;
            continue;
        }
        let declared = file.size();
        tracker.write_file(&mut file, &outpath, declared)?;
        note_main_exe(&mut main_exe, &outpath);
    }
    Ok(main_exe)
}

/// 跨平台归档条目路径安全校验：拒绝绝对路径、Windows 盘符前缀及任意 `/` 或 `\` 分隔的 `..`。
fn is_unsafe_archive_path(entry_path: &Path) -> bool {
    if entry_path.components().any(|comp| {
        matches!(
            comp,
            Component::Prefix(_) | Component::RootDir | Component::ParentDir
        )
    }) {
        return true;
    }
    let raw = entry_path.to_string_lossy();
    if raw.starts_with(['/', '\\']) {
        return true;
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    raw.split(['/', '\\']).any(|seg| seg == "..")
}

/// tar 条目路径防穿越拼接（对齐 zip `enclosed_name` 语义）：
/// 拒绝绝对路径 / Prefix / RootDir / 任何 `..`，仅拼接 Normal/CurDir。
fn enclosed_join(base: &Path, entry_path: &Path) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for comp in entry_path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir => return None,
            Component::ParentDir => return None,
            Component::CurDir => {}
            Component::Normal(c) => out.push(c),
        }
    }
    Some(out)
}

fn unpack_tar_entries<R: Read>(
    archive: &mut tar::Archive<R>,
    staging_dir: &Path,
    tracker: &mut ExtractTracker,
) -> Result<Option<PathBuf>, String> {
    tracker.create_dir(staging_dir)?;
    let mut main_exe: Option<PathBuf> = None;
    let entries = archive.entries().map_err(|e| e.to_string())?;
    for entry_res in entries {
        // 条目计数前置于一切过滤：目录 / 软链 / 硬链 / 穿越条目同样占配额。
        tracker.count_entry()?;
        let mut entry = entry_res.map_err(|e| e.to_string())?;
        let entry_path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            continue;
        }
        // 穿越校验前置：绝对路径 / Prefix / RootDir / 任何 `..` 直接跳过。
        if is_unsafe_archive_path(&entry_path) {
            continue;
        }
        // 完整保留归档内相对层级落入暂存目录；单顶层公共目录剥离推迟到全部解包完成后统一判定，
        // 避免无条件剥首段把 `bin/` + `lib/` + `etc/` 多根包拍扁冲突。
        let normals: Vec<std::ffi::OsString> = entry_path
            .components()
            .filter_map(|c| match c {
                Component::Normal(s) => Some(s.to_os_string()),
                _ => None,
            })
            .collect();
        if normals.is_empty() {
            continue;
        }
        let rel: PathBuf = normals.iter().collect();
        let Some(outpath) = enclosed_join(staging_dir, &rel) else {
            continue;
        };
        if entry_type.is_dir() {
            tracker.create_dir(&outpath)?;
            continue;
        }
        let declared = entry.header().size().unwrap_or(0);
        let _mode = entry.header().mode().unwrap_or(0);
        tracker.write_file(&mut entry, &outpath, declared)?;

        #[cfg(unix)]
        {
            // 权限按可执行位二值判定：有任一 exec 位 → 0o755（二进制/脚本可直接执行），
            // 否则 0o644：无 exec 位的普通文件按普通数据落盘，不兜底成全员可执行，
            // 也不保留归档中的 setuid/setgid/sticky 等特权位。
            use std::os::unix::fs::PermissionsExt;
            let perm_bits = if _mode & 0o111 != 0 { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&outpath, std::fs::Permissions::from_mode(perm_bits));
        }

        note_main_exe(&mut main_exe, &outpath);
    }
    Ok(main_exe)
}

/// 便携 Tarball 解压安装体（跨平台；默认以 `app_id` 为快捷方式名）。
#[cfg(test)]
pub fn install_portable_tarball(
    installer_path: &Path,
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    install_portable_tarball_with_name(installer_path, app_id, None, custom_portable_dir)
}

/// 便携 Tarball 解压安装体（跨平台；带展示名，供桌面快捷方式统一命名）：
/// 支持 `.tar.gz/.tgz` (gzip)、`.tar.xz` (xz)、`.tar` (plain)；
/// `.tar.bz2` 暂不支持，返回明确错误（不引入 bzip2 依赖）。
pub fn install_portable_tarball_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(app_id, custom_portable_dir);
    install_portable_tarball_into(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
    )
}

fn install_portable_tarball_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
    limits: ExtractLimits,
) -> Result<InstallOutcome, String> {
    let lower = installer_path.as_os_str().to_string_lossy().to_lowercase();

    if lower.ends_with(".tar.bz2") {
        return Err(format!(
            "暂不支持 .tar.bz2 解压 (文件: {})。请使用 .tar.gz/.tar.xz/.tar 分发包",
            installer_path.display()
        ));
    }

    let (kind, reader): (&str, Box<dyn Read>) =
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            let file = open_buffered(installer_path)?;
            ("TAR.GZ", Box::new(flate2::read::GzDecoder::new(file)))
        } else if lower.ends_with(".tar.xz") {
            let file = open_buffered(installer_path)?;
            ("TAR.XZ", Box::new(xz2::read::XzDecoder::new(file)))
        } else if lower.ends_with(".tar") {
            let file = open_buffered(installer_path)?;
            ("TAR", Box::new(file))
        } else {
            return Err(format!(
                "未知 tarball 扩展名 (文件: {})。仅支持 .tar.gz/.tgz/.tar.xz/.tar",
                installer_path.display()
            ));
        };

    commit_portable_staging(
        app_dir,
        shortcut_label,
        "已解压至便携目录",
        |staging_dir| {
            let mut archive = tar::Archive::new(reader);
            let mut tracker = ExtractTracker::new(limits);
            let main_exe =
                unpack_tar_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
                    tracker.rollback();
                    format!(
                        "解压 {} 归档失败 (文件: {}): {}",
                        kind,
                        installer_path.display(),
                        abort_message(&reason)
                    )
                })?;

            // 仅当全部条目共享唯一顶层公共目录时剥离该目录，多根或含顶层文件时完整保留原结构。
            let promote_dir =
                single_top_level_dir(staging_dir).unwrap_or_else(|| staging_dir.to_path_buf());
            Ok((promote_dir, main_exe))
        },
    )
}

/// 明确的平台 / 架构 / libc 词：出现在文件名末尾（以 `-` `_` `.` 分隔）即可剥离。
const BINARY_PLATFORM_TOKENS: &[&str] = &[
    "x86_64",
    "x86-64",
    "gnueabihf",
    "musleabihf",
    "musleabi",
    "aarch64",
    "riscv64",
    "ppc64le",
    "darwin",
    "macos",
    "linux",
    "armv7l",
    "armv7",
    "armhf",
    "arm64",
    "amd64",
    "s390x",
    "i686",
    "i386",
    "ia32",
    "musl",
    "osx",
];

/// 单独出现时可能属于程序名（`foo-static`、`x-mac`）的词：仅当紧邻明确平台词，
/// 或前面已剥离过平台后缀（如 `tool-x86_64-pc-linux-gnu`）时才剥离。
const BINARY_AMBIGUOUS_TOKENS: &[&str] = &[
    "universal",
    "unknown",
    "apple",
    "glibc",
    "static",
    "unix",
    "mac",
    "x86",
    "x64",
    "arm",
    "gnu",
    "pc",
];

/// 若 `lower` 以 `<分隔符><tok>` 结尾，返回该分隔符的字节偏移。
fn suffix_token_sep_idx(lower: &str, tok: &str) -> Option<usize> {
    if !lower.ends_with(tok) || lower.len() <= tok.len() {
        return None;
    }
    let sep_idx = lower.len() - tok.len() - 1;
    matches!(lower.as_bytes()[sep_idx], b'-' | b'_' | b'.').then_some(sep_idx)
}

fn is_version_suffix_token(tok_lower: &str) -> bool {
    let body = tok_lower.strip_prefix('v').unwrap_or(tok_lower);
    let parts: Vec<&str> = body.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// 剥离单文件二进制末尾的平台、架构、libc 与版本号后缀（如 `herdr-linux-aarch64` -> `herdr`），
/// 仅保留安全单段文件名；若剥离后为空则回退原文件名。
pub fn clean_portable_binary_name(raw_filename: &str) -> String {
    let base = Path::new(raw_filename.trim())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .replace(['/', '\\'], "");
    if base.is_empty() || base == "." || base == ".." {
        return "app".to_string();
    }

    let mut cur = base.as_str();
    let mut stripped_platform = false;
    loop {
        // ASCII 小写化保持字节长度不变，`lower` 的偏移可直接用于切片 `cur`。
        let lower = cur.to_ascii_lowercase();
        let mut stripped_len: Option<usize> = None;

        let platform_hit = BINARY_PLATFORM_TOKENS
            .iter()
            .find_map(|tok| suffix_token_sep_idx(&lower, tok));
        if platform_hit.is_some() {
            stripped_len = platform_hit;
            stripped_platform = true;
        } else if let Some(sep_idx) = BINARY_AMBIGUOUS_TOKENS
            .iter()
            .find_map(|tok| suffix_token_sep_idx(&lower, tok))
        {
            let prev_is_platform = lower[..sep_idx]
                .rsplit(['-', '_', '.'])
                .next()
                .is_some_and(|prev| BINARY_PLATFORM_TOKENS.contains(&prev));
            if stripped_platform || prev_is_platform {
                stripped_len = Some(sep_idx);
                stripped_platform = true;
            }
        }

        if stripped_len.is_none() {
            if let Some(sep_idx) = lower.rfind(['-', '_']) {
                let tail = &lower[sep_idx + 1..];
                if is_version_suffix_token(tail) {
                    stripped_len = Some(sep_idx);
                }
            }
        }

        match stripped_len {
            Some(idx) if !cur[..idx].is_empty() => cur = &cur[..idx],
            _ => break,
        }
    }

    cur.to_string()
}

/// 单文件便携二进制安装体（Linux / macOS 无后缀可执行文件）：
/// 复制至便携隔离目录、去除平台架构后缀并设置可执行权限（Unix `0o755`）。
pub fn install_portable_binary_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(app_id, custom_portable_dir);
    install_portable_binary_into(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        &app_dir,
    )
}

fn install_portable_binary_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
) -> Result<InstallOutcome, String> {
    if !installer_path.is_file() {
        return Err(format!(
            "便携二进制文件不存在: {}",
            installer_path.display()
        ));
    }
    let raw_name = installer_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("无效的便携二进制文件名: {}", installer_path.display()))?;
    let bin_name = clean_portable_binary_name(raw_name);

    commit_portable_staging(
        app_dir,
        shortcut_label,
        "已安装单文件便携程序至",
        |staging_dir| {
            std::fs::create_dir_all(staging_dir)
                .map_err(|e| format!("创建暂存目录失败 ({}): {}", staging_dir.display(), e))?;
            let dest = staging_dir.join(&bin_name);
            std::fs::copy(installer_path, &dest).map_err(|e| {
                format!(
                    "复制便携二进制失败 ({} -> {}): {}",
                    installer_path.display(),
                    dest.display(),
                    e
                )
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| format!("设置可执行权限失败 ({}): {}", dest.display(), e))?;
            }
            Ok((staging_dir.to_path_buf(), None))
        },
    )
}

#[cfg(test)]
#[path = "executor_portable_tests.rs"]
mod extract_guard_tests;
