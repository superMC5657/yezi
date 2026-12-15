use super::platform::InstallOutcome;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static STAGE_NONCE: AtomicU64 = AtomicU64::new(0);

pub const YEZI_MANIFEST_FILE: &str = ".yezi-manifest.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutPolicy {
    CreateIfMissing,
    RefreshExistingOnly,
    Never,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PortableManifest {
    schema: u32,
    files: Vec<String>,
}

/// 便携包主程序可能与仓库异名。仅认清单内唯一、非辅助的根目录 EXE；
/// 清单路径不参与目录遍历，调用方还须核实文件存在。
pub(super) fn single_manifest_exe(
    dir: &Path,
    app_name: &str,
    id: &str,
) -> io::Result<Option<String>> {
    let path = dir.join(YEZI_MANIFEST_FILE);
    if !path.try_exists()? || !path.symlink_metadata()?.is_file() {
        return Ok(None);
    }
    let manifest: PortableManifest =
        serde_json::from_reader(File::open(path)?.take(8 * 1024 * 1024))?;
    if manifest.schema != 1 {
        return Ok(None);
    }
    let mut names = manifest.files.into_iter().filter(|name| {
        !name.contains(['/', '\\', ':'])
            && name.to_ascii_lowercase().ends_with(".exe")
            && super::managed::is_program_candidate(app_name, id, name)
    });
    let first = names.next();
    Ok(first.filter(|_| names.next().is_none()))
}

/// 在目标目录同级构造唯一临时目录路径（同卷保障原子 `rename`）。
pub(crate) fn sibling_temp_dir(dest_dir: &Path, tag: &str) -> Result<PathBuf, String> {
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
pub(crate) struct StagingDirGuard(Option<PathBuf>);

impl StagingDirGuard {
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

impl Drop for StagingDirGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            if p.exists() {
                let _ = std::fs::remove_dir_all(p);
            }
        }
    }
}

pub(crate) fn is_windows_lock_error(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32))
}

/// 同卷目录/文件重命名（Windows 下短暂文件索引占用时有界重试）。
pub(crate) fn rename_with_retry_using<F>(from: &Path, to: &Path, mut rename_fn: F) -> io::Result<()>
where
    F: FnMut(&Path, &Path) -> io::Result<()>,
{
    let mut last_err: Option<io::Error> = None;
    for attempt in 0..5 {
        match rename_fn(from, to) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let transient = cfg!(target_os = "windows") && is_windows_lock_error(&e);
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

/// 同卷目录/文件重命名（Windows 下短暂文件索引占用时有界重试）。
pub(crate) fn rename_dir_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    rename_with_retry_using(from, to, |f, t| std::fs::rename(f, t))
}

/// 原子替换目录：
/// - 首次安装直接 `rename(source -> dest)`；
/// - 覆盖升级先 `rename(dest -> .bak)`，再 `rename(source -> dest)`，任一步失败立即恢复 `.bak`，
///   确保升级中断绝不破坏既有可用版本。
pub(crate) fn atomic_swap_dir_with<F>(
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

pub(crate) fn atomic_swap_dir(source_dir: &Path, dest_dir: &Path) -> Result<(), String> {
    atomic_swap_dir_with(source_dir, dest_dir, rename_dir_with_retry)
}

/// 若暂存目录仅含唯一顶层真实目录（非软链、非 macOS `.app` 包、且无并列顶层文件/目录），
/// 返回该单根目录以便剥离；多根结构（如 `bin/`、`lib/`、`etc/`）或含顶层文件时返回 `None`。
fn single_top_level_dir(staging_dir: &Path) -> Result<Option<PathBuf>, String> {
    let mut entries = std::fs::read_dir(staging_dir).map_err(|e| e.to_string())?;
    let Some(first) = entries.next().transpose().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    if entries
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .is_some()
        || !first.file_type().map_err(|e| e.to_string())?.is_dir()
        || first
            .file_name()
            .to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(".app")
    {
        return Ok(None);
    }
    Ok(Some(first.path()))
}

/// 便携版桌面快捷方式命名：优先应用展示名，缺失或空白时回退规范 `app_id`。
pub(crate) fn portable_shortcut_label<'a>(app_name: Option<&'a str>, app_id: &'a str) -> &'a str {
    match app_name {
        Some(name) if !name.trim().is_empty() => name,
        _ => app_id,
    }
}

/// 解压防护上限：累计未压缩字节与条目数，zip/tar 炸弹防磁盘耗尽。
#[derive(Debug, Clone, Copy)]
pub struct ExtractLimits {
    pub max_total_bytes: u64,
    pub max_entries: usize,
}

pub const DEFAULT_EXTRACT_LIMITS: ExtractLimits = ExtractLimits {
    max_total_bytes: 8 * 1024 * 1024 * 1024,
    max_entries: 65_536,
};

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

pub(crate) fn rollback_extracted(written: &[PathBuf], created_dirs: &[PathBuf]) {
    for p in written {
        let _ = std::fs::remove_file(p);
    }
    for d in created_dirs.iter().rev() {
        let _ = std::fs::remove_dir(d);
    }
}

pub(crate) fn create_dir_all_tracked(dir: &Path, created: &mut Vec<PathBuf>) -> io::Result<()> {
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

const EXTRACT_IO_BUF: usize = 64 * 1024;

fn open_buffered(path: &Path) -> Result<io::BufReader<File>, String> {
    File::open(path)
        .map(|f| io::BufReader::with_capacity(EXTRACT_IO_BUF, f))
        .map_err(|e| e.to_string())
}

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

pub(crate) struct ExtractTracker {
    limits: ExtractLimits,
    written: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    total_bytes: u64,
    entries: usize,
    strict: bool,
    spellings: std::collections::HashMap<String, PathBuf>,
    names_budget: usize,
}

impl ExtractTracker {
    pub(crate) fn new(limits: ExtractLimits) -> Self {
        Self {
            limits,
            written: Vec::new(),
            created_dirs: Vec::new(),
            total_bytes: 0,
            entries: 0,
            strict: false,
            spellings: Default::default(),
            names_budget: 64 * 1024 * 1024,
        }
    }

    // Single-file classification must not silently discard an unsafe sidecar.
    fn omitted(&self) -> Result<(), String> {
        if self.strict {
            Err("归档包含链接、特殊文件或不安全路径".into())
        } else {
            Ok(())
        }
    }

    fn check_name(&mut self, relative: &Path) -> Result<(), String> {
        let mut prefix = PathBuf::new();
        let mut depth = 0;
        for c in relative.components() {
            if let Component::Normal(name) = c {
                let name = name.to_str().ok_or("无效归档文件名")?;
                depth += 1;
                if depth > 64 || !super::single_file::safe_component(name) {
                    return Err("不安全的归档文件名".into());
                }
                prefix.push(name);
                self.names_budget = self
                    .names_budget
                    .checked_sub(prefix.as_os_str().len())
                    .ok_or("归档路径总长超过上限")?;
                let key = prefix.to_string_lossy().to_lowercase();
                if self.spellings.entry(key).or_insert_with(|| prefix.clone()) != &prefix {
                    return Err("归档包含大小写冲突".into());
                }
            }
        }
        Ok(())
    }

    fn count_entry(&mut self) -> Result<(), String> {
        self.entries += 1;
        check_extract_quota(self.limits, self.total_bytes, 0, self.entries)
    }

    fn create_dir(&mut self, dir: &Path) -> Result<(), String> {
        create_dir_all_tracked(dir, &mut self.created_dirs)
            .map_err(|e| format!("创建目录失败 ({}): {}", dir.display(), e))
    }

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
        let outfile = File::create_new(outpath)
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

fn normalize_manifest_rel(rel: &Path) -> String {
    rel.components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn manifest_key(rel_slash: &str) -> String {
    if cfg!(target_os = "windows") {
        rel_slash.to_ascii_lowercase()
    } else {
        rel_slash.to_string()
    }
}

fn collect_relative_files_inner(
    root: &Path,
    cur: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries =
        std::fs::read_dir(cur).map_err(|e| format!("读取目录失败 ({}): {}", cur.display(), e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname == YEZI_MANIFEST_FILE || fname.starts_with(".yezi-") {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            collect_relative_files_inner(root, &p, out)?;
        } else if meta.is_file() {
            if let Ok(rel) = p.strip_prefix(root) {
                let slash = normalize_manifest_rel(rel);
                if !slash.is_empty() {
                    out.push((slash, rel.to_path_buf()));
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn collect_relative_files(root: &Path) -> Result<Vec<String>, String> {
    let mut pairs = Vec::new();
    collect_relative_files_inner(root, root, &mut pairs)?;
    let mut names: Vec<String> = pairs.into_iter().map(|(s, _)| s).collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn is_legacy_user_data_entry(rel_slash: &str) -> bool {
    let lower = rel_slash.to_ascii_lowercase();
    let first_seg = lower.split('/').next().unwrap_or("");
    if matches!(
        first_seg,
        "config" | "data" | "profiles" | "userdata" | "plugins"
    ) {
        return true;
    }
    let fname = lower.rsplit('/').next().unwrap_or("");
    if fname.starts_with("license") || fname.starts_with("readme") {
        return false;
    }
    const USER_EXTS: &[&str] = &[
        ".json", ".yaml", ".yml", ".toml", ".ini", ".conf", ".db", ".sqlite", ".sqlite3", ".env",
        ".txt",
    ];
    USER_EXTS.iter().any(|ext| fname.ends_with(ext))
}

fn preserve_user_data_before_swap(existing_dir: &Path, promote_dir: &Path) -> Result<(), String> {
    let manifest_path = existing_dir.join(YEZI_MANIFEST_FILE);
    let tracked: Option<HashSet<String>> = if manifest_path.is_file() {
        std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<PortableManifest>(&raw).ok())
            .map(|m| m.files.into_iter().map(|f| manifest_key(&f)).collect())
    } else {
        None
    };

    let mut existing_files = Vec::new();
    collect_relative_files_inner(existing_dir, existing_dir, &mut existing_files)?;

    for (slash, rel_path) in existing_files {
        let should_keep = match &tracked {
            Some(set) => !set.contains(&manifest_key(&slash)),
            None => is_legacy_user_data_entry(&slash),
        };
        if !should_keep {
            continue;
        }
        let dest = promote_dir.join(&rel_path);
        if dest.exists() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("迁移用户数据父目录失败 ({}): {}", parent.display(), e))?;
        }
        let src = existing_dir.join(&rel_path);
        std::fs::copy(&src, &dest).map_err(|e| {
            format!(
                "迁移用户数据文件失败 ({} -> {}): {}",
                src.display(),
                dest.display(),
                e
            )
        })?;
    }
    Ok(())
}

fn write_portable_manifest(promote_dir: &Path, fresh_files: Vec<String>) -> Result<(), String> {
    let manifest = PortableManifest {
        schema: 1,
        files: fresh_files,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("序列化便携清单失败: {}", e))?;
    std::fs::write(promote_dir.join(YEZI_MANIFEST_FILE), json)
        .map_err(|e| format!("写入便携清单失败: {}", e))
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
    let policy = if app_dir.exists() {
        ShortcutPolicy::RefreshExistingOnly
    } else {
        ShortcutPolicy::CreateIfMissing
    };
    install_portable_zip_into_with_policy(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        app_id,
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
        policy,
    )
}

#[derive(Clone, Copy)]
pub(super) struct StagingPolicy {
    pub os: yezi_assets::DetectedOs,
    pub shortcuts: ShortcutPolicy,
}

impl From<ShortcutPolicy> for StagingPolicy {
    fn from(shortcuts: ShortcutPolicy) -> Self {
        Self {
            os: yezi_assets::TargetHost::current().os,
            shortcuts,
        }
    }
}

/// 仅单文件复制可直接指定入口。归档必须通过新清单和暂存目录独立确认主程序。
fn commit_portable_staging<F>(
    app_dir: &Path,
    shortcut_label: &str,
    app_id: &str,
    policy: StagingPolicy,
    populate: F,
) -> Result<PathBuf, String>
where
    F: FnOnce(&Path) -> Result<(PathBuf, Option<PathBuf>), String>,
{
    if let Some(parent) = app_dir.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建便携父目录失败 ({}): {}", parent.display(), e))?;
    }
    let staging_path = sibling_temp_dir(app_dir, "stage")?;
    // Never validate or clean up a staging tree left by another process.
    std::fs::create_dir(&staging_path)
        .map_err(|err| format!("创建便携暂存目录失败 ({}): {err}", staging_path.display()))?;
    let mut staging_guard = StagingDirGuard::new(staging_path);
    let staging_dir = staging_guard.path().to_path_buf();

    let (promote_dir, copied_binary) = populate(&staging_dir)?;
    let fresh_files = collect_relative_files(&promote_dir)?;
    write_portable_manifest(&promote_dir, fresh_files)?;

    // Do not consult PATH, other installations or files carried over from
    // the old tree. A bad archive must fail while the old tree is still live.
    #[cfg(target_os = "windows")]
    let is_archive = copied_binary.is_none();
    let staged_entry = match copied_binary {
        Some(file) if super::managed::executable_entry(&file, policy.os) => file,
        Some(_) => return Err("便携程序入口不适用于目标平台".to_string()),
        None => super::managed::program_entry_for(&promote_dir, shortcut_label, app_id, policy.os)
            .map_err(|err| format!("无法检查便携包主程序：{err}"))?
            .ok_or("便携包中未找到可确认的主程序，未安装或替换现有应用")?,
    };
    if staged_entry
        .metadata()
        .map_err(|err| err.to_string())?
        .len()
        == 0
    {
        return Err("便携包主程序为空，未安装或替换现有应用".to_string());
    }
    let relative = staged_entry
        .strip_prefix(&promote_dir)
        .map_err(|_| "便携程序入口不在暂存目录内")?;
    let main_exe = app_dir.join(relative);

    if app_dir.exists() {
        preserve_user_data_before_swap(app_dir, &promote_dir)?;
    }
    atomic_swap_dir(&promote_dir, app_dir)?;
    if promote_dir == staging_dir {
        staging_guard.disarm();
    }

    #[cfg(target_os = "windows")]
    if is_archive
        && main_exe
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        let exe = &main_exe;
        match policy.shortcuts {
            ShortcutPolicy::CreateIfMissing => {
                crate::installer::paths::create_desktop_shortcut(shortcut_label, exe);
            }
            ShortcutPolicy::RefreshExistingOnly => {
                if crate::installer::paths::find_desktop_shortcut(shortcut_label, app_id).is_some()
                {
                    crate::installer::paths::create_desktop_shortcut(shortcut_label, exe);
                }
            }
            ShortcutPolicy::Never => {}
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = policy.shortcuts;

    Ok(main_exe)
}

pub(super) fn install_portable_archive_entry(
    archive: &Path,
    kind: &super::AssetKind,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    limits: ExtractLimits,
    policy: StagingPolicy,
) -> Result<PathBuf, String> {
    commit_portable_staging(app_dir, shortcut_label, app_id, policy, |stage| {
        let dir = unpack_archive_with_limits(archive, kind, stage, limits)?;
        Ok((dir, None))
    })
}

#[cfg(test)]
pub(crate) fn install_portable_zip_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
    limits: ExtractLimits,
) -> Result<InstallOutcome, String> {
    install_portable_zip_into_with_policy(
        installer_path,
        shortcut_label,
        shortcut_label,
        app_dir,
        limits,
        ShortcutPolicy::Never,
    )
}

pub fn install_portable_zip_into_with_policy(
    installer_path: &Path,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    limits: ExtractLimits,
    shortcut_policy: ShortcutPolicy,
) -> Result<InstallOutcome, String> {
    install_portable_archive_entry(
        installer_path,
        &super::AssetKind::PortableZip,
        shortcut_label,
        app_id,
        app_dir,
        limits,
        shortcut_policy.into(),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已解压至便携目录: {app_dir:?}"
    )))
}

pub(crate) fn unpack_zip_to_staging(
    installer_path: &Path,
    staging_dir: &Path,
    limits: ExtractLimits,
) -> Result<PathBuf, String> {
    unpack_zip_checked(installer_path, staging_dir, limits, false)
}

// ZipArchive indexes by filename and may collapse duplicate names. Check
// the declared directory count before using that index to classify a binary.
fn zip_entry_count(path: &Path) -> Result<usize, String> {
    use std::io::{Seek, SeekFrom};
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let n = file
        .metadata()
        .map_err(|e| e.to_string())?
        .len()
        .min(65535 + 22);
    file.seek(SeekFrom::End(-(n as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; n as usize];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let mut counts = tail
        .windows(22)
        .enumerate()
        .filter(|(index, w)| {
            w.starts_with(b"PK\x05\x06")
                && index + 22 + u16::from_le_bytes([w[20], w[21]]) as usize == tail.len()
        })
        .map(|(_, w)| u16::from_le_bytes([w[10], w[11]]));
    match (counts.next(), counts.next()) {
        (Some(count), None) if count < u16::MAX => Ok(count as usize),
        _ => Err("ZIP 目录不明确或条目过多".into()),
    }
}

fn unpack_zip_checked(
    installer_path: &Path,
    staging_dir: &Path,
    limits: ExtractLimits,
    strict: bool,
) -> Result<PathBuf, String> {
    let file = open_buffered(installer_path)?;
    let expected = strict
        .then(|| zip_entry_count(installer_path))
        .transpose()?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| {
        format!(
            "打开 ZIP 归档失败 (文件: {}): {}。仅支持 .zip 格式，不支持 .7z",
            installer_path.display(),
            e
        )
    })?;
    if expected.is_some_and(|n| n != archive.len()) {
        return Err("ZIP 条目重名或目录不一致".into());
    }
    let mut tracker = ExtractTracker::new(limits);
    tracker.strict = strict;
    unpack_zip_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
        tracker.rollback();
        abort_message(&reason)
    })?;
    let promote_dir =
        single_top_level_dir(staging_dir)?.unwrap_or_else(|| staging_dir.to_path_buf());
    Ok(promote_dir)
}

/// 统一归档解包入口（供 `inplace.rs` 与 `platform/macos.rs` 复用，避免重复解包代码）。
pub(crate) fn unpack_archive_to_staging(
    archive_path: &Path,
    archive_kind: &super::AssetKind,
    staging_dir: &Path,
) -> Result<PathBuf, String> {
    unpack_archive_with_limits(
        archive_path,
        archive_kind,
        staging_dir,
        DEFAULT_EXTRACT_LIMITS,
    )
}

pub(super) fn unpack_single(
    archive: &Path,
    kind: &super::AssetKind,
    stage: &Path,
) -> Result<PathBuf, String> {
    match kind {
        super::AssetKind::PortableZip => {
            unpack_zip_checked(archive, stage, DEFAULT_EXTRACT_LIMITS, true)
        }
        super::AssetKind::PortableTarball => {
            unpack_tarball_checked(archive, stage, DEFAULT_EXTRACT_LIMITS, true)
        }
        _ => Err("不支持该归档类型".into()),
    }
}

fn unpack_archive_with_limits(
    archive_path: &Path,
    archive_kind: &super::AssetKind,
    staging_dir: &Path,
    limits: ExtractLimits,
) -> Result<PathBuf, String> {
    match archive_kind {
        super::AssetKind::PortableZip => unpack_zip_to_staging(archive_path, staging_dir, limits),
        super::AssetKind::PortableTarball => {
            unpack_tarball_to_staging(archive_path, staging_dir, limits)
        }
        other => Err(format!("不支持的归档资产类型: {}", other.as_str())),
    }
}

fn unpack_zip_entries<R: Read + io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    app_dir: &Path,
    tracker: &mut ExtractTracker,
) -> Result<(), String> {
    tracker.create_dir(app_dir)?;
    for i in 0..archive.len() {
        tracker.count_entry()?;
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("读取 ZIP 条目 #{} 失败: {}", i, e))?;
        if file.is_symlink()
            || is_unsafe_archive_path(Path::new(file.name()))
            || file
                .unix_mode()
                .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000 | 0o040000))
        {
            tracker.omitted()?;
            continue;
        }
        let Some(relative) = file.enclosed_name() else {
            tracker.omitted()?;
            continue;
        };
        tracker.check_name(&relative)?;
        let outpath = app_dir.join(relative);
        if file.is_dir() {
            tracker.create_dir(&outpath)?;
            continue;
        }
        let declared = file.size();
        tracker.write_file(&mut file, &outpath, declared)?;
        #[cfg(unix)]
        if let Some(mode) = file.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let perm_bits = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&outpath, std::fs::Permissions::from_mode(perm_bits));
        }
    }
    Ok(())
}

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

fn enclosed_join(base: &Path, entry_path: &Path) -> Option<PathBuf> {
    let mut out = base.to_path_buf();
    for comp in entry_path.components() {
        match comp {
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return None,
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
) -> Result<(), String> {
    tracker.create_dir(staging_dir)?;
    let entries = archive.entries().map_err(|e| e.to_string())?;
    for entry_res in entries {
        tracker.count_entry()?;
        let mut entry = entry_res.map_err(|e| e.to_string())?;
        let entry_path = entry.path().map_err(|e| e.to_string())?.into_owned();
        let entry_type = entry.header().entry_type();
        if !(entry_type.is_dir() || entry_type.is_file()) || is_unsafe_archive_path(&entry_path) {
            tracker.omitted()?;
            continue;
        }
        tracker.check_name(&entry_path)?;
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
        let declared = entry.header().size().map_err(|e| e.to_string())?;
        let _mode = entry.header().mode().unwrap_or(0);
        tracker.write_file(&mut entry, &outpath, declared)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perm_bits = if _mode & 0o111 != 0 { 0o755 } else { 0o644 };
            let _ = std::fs::set_permissions(&outpath, std::fs::Permissions::from_mode(perm_bits));
        }
    }
    Ok(())
}

#[cfg(test)]
pub fn install_portable_tarball(
    installer_path: &Path,
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    install_portable_tarball_with_name(installer_path, app_id, None, custom_portable_dir)
}

pub fn install_portable_tarball_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(app_id, custom_portable_dir);
    let policy = if app_dir.exists() {
        ShortcutPolicy::RefreshExistingOnly
    } else {
        ShortcutPolicy::CreateIfMissing
    };
    install_portable_tarball_into_with_policy(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        app_id,
        &app_dir,
        DEFAULT_EXTRACT_LIMITS,
        policy,
    )
}

#[cfg(test)]
pub(crate) fn install_portable_tarball_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
    limits: ExtractLimits,
) -> Result<InstallOutcome, String> {
    install_portable_tarball_into_with_policy(
        installer_path,
        shortcut_label,
        shortcut_label,
        app_dir,
        limits,
        ShortcutPolicy::Never,
    )
}

pub(crate) fn unpack_tarball_to_staging(
    installer_path: &Path,
    staging_dir: &Path,
    limits: ExtractLimits,
) -> Result<PathBuf, String> {
    unpack_tarball_checked(installer_path, staging_dir, limits, false)
}

fn unpack_tarball_checked(
    installer_path: &Path,
    staging_dir: &Path,
    limits: ExtractLimits,
    strict: bool,
) -> Result<PathBuf, String> {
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

    let mut archive = tar::Archive::new(reader);
    let mut tracker = ExtractTracker::new(limits);
    tracker.strict = strict;
    unpack_tar_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
        tracker.rollback();
        format!(
            "解压 {} 归档失败 (文件: {}): {}",
            kind,
            installer_path.display(),
            abort_message(&reason)
        )
    })?;

    let promote_dir =
        single_top_level_dir(staging_dir)?.unwrap_or_else(|| staging_dir.to_path_buf());
    Ok(promote_dir)
}

pub fn install_portable_tarball_into_with_policy(
    installer_path: &Path,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    limits: ExtractLimits,
    shortcut_policy: ShortcutPolicy,
) -> Result<InstallOutcome, String> {
    install_portable_archive_entry(
        installer_path,
        &super::AssetKind::PortableTarball,
        shortcut_label,
        app_id,
        app_dir,
        limits,
        shortcut_policy.into(),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已解压至便携目录: {app_dir:?}"
    )))
}

pub use yezi_model::path_utils::clean_portable_binary_name;

pub fn install_portable_binary_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::dirs_or_fallback_with_base(app_id, custom_portable_dir);
    install_portable_binary_into_with_policy(
        installer_path,
        portable_shortcut_label(app_name, app_id),
        app_id,
        &app_dir,
        ShortcutPolicy::Never,
    )
}

#[cfg(test)]
pub(crate) fn install_portable_binary_into(
    installer_path: &Path,
    shortcut_label: &str,
    app_dir: &Path,
) -> Result<InstallOutcome, String> {
    install_portable_binary_into_with_policy(
        installer_path,
        shortcut_label,
        shortcut_label,
        app_dir,
        ShortcutPolicy::Never,
    )
}

pub fn install_portable_binary_into_with_policy(
    installer_path: &Path,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    shortcut_policy: ShortcutPolicy,
) -> Result<InstallOutcome, String> {
    install_portable_binary_entry(
        installer_path,
        shortcut_label,
        app_id,
        app_dir,
        shortcut_policy.into(),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已安装单文件便携程序至: {app_dir:?}"
    )))
}

pub(super) fn install_portable_binary_entry(
    installer_path: &Path,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    shortcut_policy: StagingPolicy,
) -> Result<PathBuf, String> {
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
        app_id,
        shortcut_policy,
        |staging_dir| {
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
            Ok((staging_dir.to_path_buf(), Some(dest)))
        },
    )
}

#[cfg(test)]
#[path = "executor_portable_tests.rs"]
mod extract_guard_tests;
