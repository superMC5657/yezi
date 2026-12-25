use super::platform::InstallOutcome;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
pub(super) use yezi_model::path_utils::PortableManifest;
pub use yezi_model::path_utils::YEZI_MANIFEST_FILE;

#[cfg(test)]
static STAGE_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutPolicy {
    CreateIfMissing,
    RefreshExistingOnly,
    Never,
}

/// 清单统一使用 /，Windows 的文件身份校验要求本机路径分隔符。
pub(super) fn manifest_path(entry: &str) -> PathBuf {
    #[cfg(windows)]
    let entry = entry.replace('/', "\\");
    PathBuf::from(entry)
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
#[cfg(test)]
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

/// 原子替换目录：
/// - 首次安装直接 `rename(source -> dest)`；
/// - 覆盖升级先 `rename(dest -> .bak)`，再 `rename(source -> dest)`，任一步失败立即恢复 `.bak`，
///   确保升级中断绝不破坏既有可用版本。
#[cfg(test)]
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
    bundle_links: Option<Vec<(PathBuf, PathBuf)>>,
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
            bundle_links: None,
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

    fn defer_bundle_link(&mut self, path: &Path, target: PathBuf) -> Result<(), String> {
        if path.as_os_str().is_empty()
            || is_unsafe_archive_path(path)
            || target.as_os_str().is_empty()
            || target.as_os_str().len() > 4096
            || target.is_absolute()
        {
            return Err("无法确认应用包内的相对链接".into());
        }
        self.check_name(path)?;
        let list = self.bundle_links.as_mut().ok_or("格式不支持链接")?;
        if list.len() >= 4096 {
            return Err("应用包链接数量超过上限".into());
        }
        list.push((path.to_owned(), target));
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

/// A live portable directory accumulates user data, caches and plugins; the
/// staged tree is already bounded by [`DEFAULT_EXTRACT_LIMITS`].
const MAX_INVENTORY_ENTRIES: usize = 1_000_000;

fn inventory(root: &Path) -> Result<BTreeMap<PathBuf, bool>, String> {
    use std::fs;
    fn visit(
        root: &Path,
        rel: &Path,
        entries: &mut BTreeMap<PathBuf, bool>,
        depth: usize,
    ) -> Result<(), String> {
        if depth > 128 {
            return Err("便携目录层级过深".into());
        }
        let current = root.join(rel);
        let err = |e: io::Error| format!("无法完整检查目录 {}: {e}", current.display());
        for entry in fs::read_dir(&current).map_err(err)? {
            let entry = entry.map_err(err)?;
            let path = rel.join(entry.file_name());
            // Symlinks and junctions are neither; cloud placeholders are files.
            let meta = fs::symlink_metadata(entry.path()).map_err(err)?;
            if !meta.is_dir() && !meta.is_file() {
                return Err(format!(
                    "发现链接或不支持的目录内容，未替换：{}",
                    path.display()
                ));
            }
            if entries.len() >= MAX_INVENTORY_ENTRIES {
                return Err("便携目录条目过多，未替换".into());
            }
            entries.insert(path.clone(), meta.is_dir());
            if meta.is_dir() {
                visit(root, &path, entries, depth + 1)?;
            }
        }
        Ok(())
    }
    let meta = std::fs::symlink_metadata(root).map_err(|e| e.to_string())?;
    if !meta.is_dir() {
        return Err("不是独立目录（或是链接），未替换".into());
    }
    let mut entries = BTreeMap::new();
    visit(root, Path::new(""), &mut entries, 0)?;
    Ok(entries)
}

fn collect_relative_files(root: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    for (path, is_dir) in inventory(root)? {
        let mut parts = Vec::new();
        for part in path.components() {
            let Component::Normal(part) = part else {
                return Err("归档路径无效".into());
            };
            let part = part
                .to_str()
                .filter(|p| {
                    super::single_file::safe_component(p)
                        && !p.to_ascii_lowercase().starts_with(".yezi-")
                })
                .ok_or("归档含不支持或保留的文件名")?;
            parts.push(part);
        }
        if !is_dir {
            files.push(parts.join("/"));
        }
    }
    Ok(files)
}

type Snapshot = BTreeMap<PathBuf, Option<String>>;

/// Observes every regular file in `root` using cheap metadata (size, time and
/// file ID). Listed files must match their pre-upgrade observation so concurrent
/// writes during upgrade are detected without repeatedly hashing the whole tree.
fn checked_snapshot(root: &Path, authorized: &super::protected::Files) -> Result<Snapshot, String> {
    let mut snapshot = Snapshot::new();
    for (rel, is_dir) in inventory(root)? {
        let path = root.join(&rel);
        let obs = match authorized.entries.get(&rel) {
            _ if is_dir => None,
            Some(expected) => {
                let current = super::single_file::observe(&path)?;
                if current != *expected {
                    return Err(format!(
                        "升级期间文件仍在变化，请关闭应用后重试：{}",
                        rel.display()
                    ));
                }
                Some(current)
            }
            None => Some(super::single_file::observe(&path)?),
        };
        snapshot.insert(rel, obs);
    }
    if !authorized.entries.keys().all(|p| snapshot.contains_key(p)) {
        return Err("原安装文件缺失，未替换".into());
    }
    Ok(snapshot)
}

// The archive can have a single top-level folder. It, not the private
// staging wrapper, may become the live directory. Protect the promoted root
// and every nested destination before copying any unowned content.
fn protect_migration_dir(src: &Path, dst: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use rustix::fs::{open, Mode, OFlags};
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC;
        let directory = |p: &Path| {
            open(p, flags, Mode::empty())
                .map(File::from)
                .map_err(|e| e.to_string())
        };
        let source = directory(src)?;
        let target = directory(dst)?;
        for f in [&source, &target] {
            let m = f.metadata().map_err(|e| e.to_string())?;
            if m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o700 != 0o700 {
                return Err("目录属主或权限无法确认，未迁移用户内容".into());
            }
        }
        // On POSIX ACL filesystems the group class is the effective mask,
        // including named users. Do not copy default ACLs from old content.
        target
            .set_permissions(std::fs::Permissions::from_mode(0o700))
            .map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    for dir in [src, dst] {
        super::leftovers::pin_private_command_dir(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// Directories are not file manifest entries. A parent of an attested old
// file that already exists independently in the new payload needs no copying.
// This never authorizes deletion: the original is retained in recovery.
fn structural_only(
    promote: &Path,
    authorized: &super::protected::Files,
    snapshot: &Snapshot,
) -> bool {
    use std::collections::BTreeSet;
    let parents: BTreeSet<_> = authorized
        .entries
        .keys()
        .flat_map(|p| p.ancestors().skip(1))
        .collect();
    snapshot.iter().all(|(rel, entry)| match entry {
        Some(_) if keeps_old(promote, authorized, rel) => false,
        Some(proof) => authorized.entries.get(rel) == Some(proof),
        None => {
            parents.contains(rel.as_path())
                && promote
                    .join(rel)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir())
        }
    })
}

/// A listed file the application changed and the new release no longer ships
/// is user state (settings written over a shipped default), so it is carried
/// over like unlisted content.
fn keeps_old(promote: &Path, authorized: &super::protected::Files, rel: &Path) -> bool {
    authorized.changed.contains(rel)
        && matches!(promote.join(rel).symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound)
}

fn copy_unowned(
    root: &Path,
    promote: &Path,
    authorized: &super::protected::Files,
    snapshot: &Snapshot,
) -> Result<(), String> {
    let replaced =
        |rel: &Path| authorized.entries.contains_key(rel) && !keeps_old(promote, authorized, rel);
    if snapshot.keys().any(|rel| !replaced(rel)) {
        // macOS extended ACLs may grant access independently of mode bits.
        // Do not move private data until we can verify their effective grants.
        if cfg!(target_os = "macos") {
            if structural_only(promote, authorized, snapshot) {
                return Ok(());
            }
            return Err("无法核实 macOS 扩展 ACL，用户内容仍在原目录；请手动处理".into());
        }
        protect_migration_dir(root, promote)?;
    }
    for (rel, file) in snapshot {
        if replaced(rel) {
            continue;
        }
        let dest = promote.join(rel);
        let conflict = |e: io::Error| format!("无法保留用户内容 {}，未替换：{e}", rel.display());
        if let Some(expected) = file {
            let src = root.join(rel);
            // Exclusive creation also catches aliased/case-insensitive collisions.
            let mut options = File::options();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut out = options.open(&dest).map_err(conflict)?;
            #[cfg(windows)]
            super::leftovers::private(&out).map_err(conflict)?;
            let input = open_ordinary_file(&src).map_err(conflict)?;
            let meta = input.metadata().map_err(conflict)?;
            // Bound the copy by the observed size so a concurrent writer cannot
            // turn it into an unbounded stream.
            let n = io::copy(&mut input.take(meta.len() + 1), &mut out).map_err(conflict)?;
            if n != meta.len() {
                return Err(format!("用户文件大小已变化，未替换：{}", rel.display()));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = meta.permissions().mode() & 0o700;
                out.set_permissions(std::fs::Permissions::from_mode(mode))
                    .map_err(conflict)?;
            }
            #[cfg(windows)]
            out.set_permissions(meta.permissions()).map_err(conflict)?;
            out.sync_all().map_err(conflict)?;
            drop(out);
            if super::single_file::observe(&src)? != *expected {
                return Err(format!(
                    "用户文件在复制期间被修改，未替换：{}",
                    rel.display()
                ));
            }
        } else {
            match std::fs::create_dir(&dest) {
                Ok(()) => (),
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && dest.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
                Err(e) => return Err(conflict(e)),
            }
            protect_migration_dir(&root.join(rel), &dest)?;
        }
    }
    Ok(())
}

fn open_ordinary_file(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("文件是重解析点"));
        }
    }
    if !meta.is_file() {
        return Err(io::Error::other("不是普通文件"));
    }
    Ok(file)
}

pub(super) fn move_directory_without_replacement(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::fs::{openat, renameat_with, Mode, OFlags, RenameFlags, CWD};
        fn parent(path: &Path) -> io::Result<File> {
            let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC;
            let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "目录路径无效");
            let mut fd = openat(CWD, "/", flags, Mode::empty())?;
            for part in path.parent().ok_or_else(invalid)?.components() {
                match part {
                    Component::RootDir => (),
                    Component::Normal(name) => fd = openat(&fd, name, flags, Mode::empty())?,
                    _ => return Err(invalid()),
                }
            }
            if !path.is_absolute() {
                return Err(invalid());
            }
            Ok(fd.into())
        }
        renameat_with(
            parent(from)?,
            from.file_name().ok_or(io::ErrorKind::InvalidInput)?,
            parent(to)?,
            to.file_name().ok_or(io::ErrorKind::InvalidInput)?,
            RenameFlags::NOREPLACE,
        )?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_WRITE_THROUGH};
        let _from =
            super::leftovers::pin_path(from.parent().ok_or(io::ErrorKind::InvalidInput)?, false)?;
        let _to =
            super::leftovers::pin_path(to.parent().ok_or(io::ErrorKind::InvalidInput)?, false)?;
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        let from = wide(from);
        let to = wide(to);
        // SAFETY: both paths are NUL-terminated; no replace and no copy flags.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub(super) fn sync_rename_parents(from: &Path, to: &Path) -> Result<(), String> {
    #[cfg(unix)]
    for path in [from, to] {
        use rustix::fs::{open, Mode, OFlags};
        let parent = path.parent().ok_or("缺少发布父目录")?;
        let flags = OFlags::DIRECTORY | OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        open(parent, flags, Mode::empty())
            .and_then(rustix::fs::fsync)
            .map_err(|e| format!("已移动目录，父目录未确认同步，请核对恢复记录：{e}"))?;
    }
    #[cfg(not(unix))]
    let _ = (from, to);
    Ok(())
}

fn publish_directory(
    promote: &Path,
    target: &Path,
    app_id: &str,
    destination: DirectoryDestination,
    journal: &super::review::Previous,
    program: &Path,
) -> Result<Option<PathBuf>, String> {
    let rename = |src: &Path, dst: &Path| {
        rename_with_retry_using(src, dst, move_directory_without_replacement)
    };
    let DirectoryDestination::Upgrade(mut authorized) = destination else {
        // An empty directory left behind is taken over; `remove_dir` only
        // removes an empty one, and the rename below never replaces anything.
        if std::fs::symlink_metadata(target).is_ok_and(|m| m.is_dir()) {
            let _ = std::fs::remove_dir(target);
        }
        journal
            .prepare_switch(
                super::publication::Object::Portable,
                target,
                promote,
                None,
                program,
            )
            .map_err(|e| e.to_string())?;
        rename(promote, target)
            .map_err(|e| format!("无法提交全新便携目录，未替换现有位置：{e}"))?;
        sync_rename_parents(promote, target)?;
        return Ok(None);
    };
    if authorized.root != target {
        return Err("原安装目录不符，未替换".into());
    }
    super::protected::check_directory_owner(target, app_id)?;
    authorized.mark_dropped_changes(promote)?;
    let snapshot = checked_snapshot(target, &authorized)?;
    copy_unowned(target, promote, &authorized, &snapshot)?;
    // Recheck before the first live write, then after parking the original.
    if checked_snapshot(target, &authorized)? != snapshot {
        return Err("原目录内容已变化，未替换".into());
    }
    let root = crate::installer::protected::private_builder()
        .prefix(".yezi-portable-recovery-")
        .tempdir_in(target.parent().ok_or("没有便携父目录")?)
        .map_err(|e| format!("创建便携恢复目录失败：{e}"))?;
    #[cfg(windows)]
    super::leftovers::pin_private_command_dir(root.path()).map_err(|e| e.to_string())?;
    let backup = root.path().join("previous");
    journal
        .prepare_switch(
            super::publication::Object::Portable,
            target,
            promote,
            Some(&backup),
            program,
        )
        .map_err(|e| e.to_string())?;
    rename(target, &backup).map_err(|e| format!("无法保全原目录，未替换：{e}"))?;
    // Never recursively delete the old tree. It can still receive writes
    // through handles opened before the rename, including after DB commit.
    let _ = root.keep();
    sync_rename_parents(target, &backup)?;
    #[cfg(all(test, target_os = "linux"))]
    super::publication::test_crash_at("old-parked");
    let result = (|| {
        // 文件快照只能确认遍历后的内容未变，归属必须以实际移走的原目录为准。
        super::protected::check_directory_owner(&backup, app_id)?;
        if checked_snapshot(&backup, &authorized)? != snapshot {
            return Err("原目录内容已变化，未替换".to_owned());
        }
        rename(promote, target).map_err(|e| format!("无法提交便携升级：{e}"))
    })();
    if let Err(e) = result {
        if journal.publication.is_some() {
            return Err(e);
        }
        return match rename(&backup, target) {
            Ok(()) => {
                if let Some(parent) = backup.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
                Err(e)
            }
            Err(rollback) => Err(format!(
                "{e}；恢复失败：{rollback}；原目录保留在 {}",
                backup.display()
            )),
        };
    }
    sync_rename_parents(promote, target)?;
    Ok(Some(backup))
}

fn write_portable_manifest(
    promote_dir: &Path,
    app_id: &str,
    fresh_files: Vec<String>,
) -> Result<(), String> {
    let manifest = PortableManifest {
        schema: 1,
        app_id: Some(yezi_model::canonical_lookup_id(app_id)),
        files: fresh_files,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("序列化便携清单失败: {}", e))?;
    std::fs::File::create(promote_dir.join(YEZI_MANIFEST_FILE))
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, json.as_bytes())?;
            file.sync_all()
        })
        .map_err(|e| format!("写入便携清单失败: {}", e))
}

/// 便携 ZIP 解压安装体（跨平台；默认以 `app_id` 为快捷方式名）。
#[cfg(test)]
pub fn install_portable_zip(
    installer_path: &Path,
    app_id: &str,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::portable_app_dir(app_id, custom_portable_dir);
    install_portable_zip_into(installer_path, app_id, &app_dir, DEFAULT_EXTRACT_LIMITS)
}

/// 便携 ZIP 解压安装体（带展示名，供桌面快捷方式统一命名）。
pub fn install_portable_zip_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::portable_app_dir(app_id, custom_portable_dir);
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

#[derive(Clone)]
pub(super) enum DirectoryDestination {
    Fresh,
    Upgrade(super::protected::Files),
}

#[derive(Clone)]
pub(super) struct StagingPolicy {
    pub host: yezi_assets::TargetHost,
    pub shortcuts: ShortcutPolicy,
    pub destination: DirectoryDestination,
    pub journal: super::review::Previous,
    pub validate: fn(&Path, &Path, yezi_assets::TargetHost) -> Result<(), String>,
}

#[derive(Debug)]
pub(super) struct PortableEntry {
    pub main: PathBuf,
    pub backup: Option<PathBuf>,
    pub proof: String,
}

pub(super) fn validate_staged_program(
    path: &Path,
    root: &Path,
    host: yezi_assets::TargetHost,
) -> Result<(), String> {
    super::single_file::validate_bundled_binary(path, root, host)
}

fn standalone_policy(shortcuts: ShortcutPolicy) -> StagingPolicy {
    StagingPolicy {
        host: super::local_target_host(),
        shortcuts,
        // Production upgrades need the installation's DB-bound file receipt.
        destination: DirectoryDestination::Fresh,
        journal: Default::default(),
        validate: validate_staged_program,
    }
}

#[cfg(test)]
fn fixture_validate(_: &Path, _: &Path, _: yezi_assets::TargetHost) -> Result<(), String> {
    // Archive plumbing fixtures intentionally contain short, inert bytes.
    Ok(())
}

#[cfg(test)]
fn fixture_policy(app_dir: &Path, shortcuts: ShortcutPolicy) -> StagingPolicy {
    StagingPolicy {
        destination: fixture_destination(app_dir).unwrap_or(DirectoryDestination::Fresh),
        journal: super::review::Previous::fixture(),
        validate: fixture_validate,
        ..standalone_policy(shortcuts)
    }
}

#[cfg(test)]
fn fixture_destination(target: &Path) -> Result<DirectoryDestination, String> {
    use std::fs;
    match target.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(DirectoryDestination::Fresh),
        Err(e) => return Err(e.to_string()),
        Ok(_) => (),
    }
    let file = target.join(YEZI_MANIFEST_FILE);
    let manifest: PortableManifest =
        serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let mut files = super::protected::Files::new(target.to_owned(), BTreeMap::new());
    for rel in std::iter::once(YEZI_MANIFEST_FILE.to_string()).chain(manifest.files) {
        let rel = manifest_path(&rel);
        files
            .entries
            .insert(rel.clone(), super::single_file::observe(&target.join(rel))?);
    }
    Ok(DirectoryDestination::Upgrade(files))
}

/// 仅单文件复制可直接指定入口。归档必须通过新清单和暂存目录独立确认主程序。
fn commit_portable_staging<F>(
    app_dir: &Path,
    shortcut_label: &str,
    app_id: &str,
    policy: StagingPolicy,
    populate: F,
) -> Result<PortableEntry, String>
where
    F: FnOnce(&Path) -> Result<(PathBuf, Option<PathBuf>), String>,
{
    let parent = app_dir.parent().ok_or("便携目录需要父目录")?;
    super::inplace::executable_destination(app_dir, policy.host)?;
    super::single_file::ensure_dir(parent)?;
    let staging_path = crate::installer::protected::private_builder()
        .prefix(".yezi-portable-stage-")
        .tempdir_in(parent)
        .map_err(|e| format!("创建便携暂存目录失败：{e}"))?
        .keep();
    let mut staging_guard = StagingDirGuard::new(staging_path);
    let staging_dir = staging_guard.path().to_path_buf();

    let (promote_dir, copied_binary) = populate(&staging_dir)?;
    let fresh_files = collect_relative_files(&promote_dir)?;
    if fresh_files.len() > DEFAULT_EXTRACT_LIMITS.max_entries {
        return Err(format!(
            "便携包文件数 {} 超过上限 {}",
            fresh_files.len(),
            DEFAULT_EXTRACT_LIMITS.max_entries
        ));
    }
    write_portable_manifest(&promote_dir, app_id, fresh_files.clone())?;

    // Do not consult PATH, other installations or files carried over from
    // the old tree. A bad archive must fail while the old tree is still live.
    let staged_entry = match copied_binary {
        Some(file) if super::managed::executable_entry(&file, policy.host.os) => file,
        Some(_) => return Err("便携程序入口不适用于目标平台".to_string()),
        None => {
            super::managed::program_entry_for(&promote_dir, shortcut_label, app_id, policy.host.os)
                .map_err(|err| format!("无法检查便携包主程序：{err}"))?
                .ok_or("便携包中未找到可确认的主程序，未安装或替换现有应用")?
        }
    };
    if staged_entry
        .metadata()
        .map_err(|err| err.to_string())?
        .len()
        == 0
    {
        return Err("便携包主程序为空，未安装或替换现有应用".to_string());
    }
    (policy.validate)(&staged_entry, &promote_dir, policy.host)?;
    let relative = staged_entry
        .strip_prefix(&promote_dir)
        .map_err(|_| "便携程序入口不在暂存目录内")?;
    let main_exe = app_dir.join(relative);

    // Only the pre-publication manifest and file identities can grant ownership.
    let mut staged = super::protected::Files::new(app_dir.to_path_buf(), BTreeMap::new());
    for entry in fresh_files
        .iter()
        .map(String::as_str)
        .chain([YEZI_MANIFEST_FILE])
    {
        let rel = manifest_path(entry);
        let proof = super::single_file::proof(&promote_dir.join(&rel))?;
        staged.entries.insert(rel, proof);
    }
    if !staged.entries.contains_key(relative) {
        return Err("未在暂存清单确认主程序".into());
    }
    let proof = serde_json::to_string(&staged).map_err(|e| e.to_string())?;
    let backup = publish_directory(
        &promote_dir,
        app_dir,
        app_id,
        policy.destination,
        &policy.journal,
        &main_exe,
    )?;
    if promote_dir == staging_dir {
        staging_guard.disarm();
    }

    // Only the engine can bind a new shortcut to a committed installation.
    let _ = policy.shortcuts;

    Ok(PortableEntry {
        main: main_exe,
        backup,
        proof,
    })
}

pub(super) fn install_portable_archive_entry(
    archive: &Path,
    kind: &super::AssetKind,
    shortcut_label: &str,
    app_id: &str,
    app_dir: &Path,
    limits: ExtractLimits,
    policy: StagingPolicy,
) -> Result<PortableEntry, String> {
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
    install_portable_zip_fixture(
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
        standalone_policy(shortcut_policy),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已解压至便携目录: {app_dir:?}"
    )))
}

#[cfg(test)]
pub(crate) fn install_portable_zip_fixture(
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
        fixture_policy(app_dir, shortcut_policy),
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
    unpack_zip_checked(installer_path, staging_dir, limits, false, false)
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
    bundle: bool,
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
    // AppX/MSIX are ZIP containers, but the EXE inside is not a portable
    // installation. Some releases rename the container to ".zip". Check only
    // reserved root members; project sources often include nested manifests.
    let mut content_types = false;
    let mut block_map = false;
    let mut package_manifest = false;
    for name in archive.file_names() {
        content_types |= name.eq_ignore_ascii_case("[Content_Types].xml");
        block_map |= name.eq_ignore_ascii_case("AppxBlockMap.xml");
        package_manifest |= name.eq_ignore_ascii_case("AppxManifest.xml")
            || name.eq_ignore_ascii_case("AppxMetadata/AppxBundleManifest.xml");
    }
    if content_types && block_map && package_manifest {
        return Err(super::capabilities::WINDOWS_APP_INSTALLER_REQUIRED.into());
    }
    let mut tracker = ExtractTracker::new(limits);
    tracker.strict = strict;
    tracker.bundle_links = bundle.then(Vec::new);
    unpack_zip_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
        tracker.rollback();
        abort_message(&reason)
    })?;
    if let Some(links) = tracker.bundle_links.take() {
        materialize_bundle_links(staging_dir, links)?;
    }
    let promote_dir =
        single_top_level_dir(staging_dir)?.unwrap_or_else(|| staging_dir.to_path_buf());
    Ok(promote_dir)
}

/// macOS 应用归档解包入口。
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn unpack_archive_to_staging(
    archive_path: &Path,
    archive_kind: &super::AssetKind,
    staging_dir: &Path,
) -> Result<PathBuf, String> {
    match archive_kind {
        super::AssetKind::PortableZip => unpack_zip_checked(
            archive_path,
            staging_dir,
            DEFAULT_EXTRACT_LIMITS,
            true,
            true,
        ),
        super::AssetKind::PortableTarball => unpack_tarball_checked(
            archive_path,
            staging_dir,
            DEFAULT_EXTRACT_LIMITS,
            true,
            true,
        ),
        _ => Err("不支持的应用包归档类型".into()),
    }
}

pub(super) fn unpack_single(
    archive: &Path,
    kind: &super::AssetKind,
    stage: &Path,
) -> Result<PathBuf, String> {
    match kind {
        super::AssetKind::PortableZip => {
            unpack_zip_checked(archive, stage, DEFAULT_EXTRACT_LIMITS, true, false)
        }
        super::AssetKind::PortableTarball => {
            unpack_tarball_checked(archive, stage, DEFAULT_EXTRACT_LIMITS, true, false)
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
        if file.is_symlink() && tracker.bundle_links.is_some() {
            if file.size() > 4096 || is_unsafe_archive_path(Path::new(file.name())) {
                return Err("应用包链接无效".into());
            }
            let rel = file.enclosed_name().ok_or("缺少应用包内相对路径")?;
            let mut target = String::new();
            (&mut file)
                .take(4097)
                .read_to_string(&mut target)
                .map_err(|e| e.to_string())?;
            tracker.defer_bundle_link(&rel, PathBuf::from(target))?;
            continue;
        }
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

/// Runs only after ordinary files have been written into a private empty staging
/// tree. No archive file can subsequently be opened through one of these links.
pub(super) fn materialize_bundle_links(
    root: &Path,
    mut links: Vec<(PathBuf, PathBuf)>,
) -> Result<(), String> {
    if links.is_empty() {
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        let _ = (root, &mut links);
        Err("当前平台无法还原应用包内链接".into())
    }
    #[cfg(unix)]
    {
        let err = |e: io::Error| e.to_string();
        let base = root.canonicalize().map_err(err)?;
        for _ in 0..64 {
            let mut deferred = Vec::new();
            let prior = links.len();
            for (rel, target) in links {
                let link = base.join(&rel);
                let app = link
                    .ancestors()
                    .find(|p| {
                        p.starts_with(&base)
                            && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
                    })
                    .ok_or("应用包链接不在 .app 内")?;
                let parent = link.parent().ok_or("应用包链接目录无效")?;
                if is_unsafe_archive_path(&rel)
                    || target.is_absolute()
                    || target.as_os_str().is_empty()
                    || link == app
                    || !parent.starts_with(app)
                    || parent.canonicalize().map_err(err)? != parent
                    || !link
                        .symlink_metadata()
                        .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
                {
                    return Err("应用包链接与其他项目冲突".into());
                }
                let mut depth = parent
                    .strip_prefix(app)
                    .map_err(|_| "应用包链接目录错误")?
                    .components()
                    .count();
                for part in target.components() {
                    match part {
                        Component::Normal(_) => depth += 1,
                        Component::CurDir => (),
                        Component::ParentDir if depth > 0 => depth -= 1,
                        _ => return Err("链接不能指向应用包外".into()),
                    }
                }
                // Resolve in dependency order, including Versions/Current links.
                match parent.join(&target).canonicalize() {
                    Ok(dest) if dest.starts_with(app) && !parent.starts_with(&dest) => {
                        std::os::unix::fs::symlink(&target, &link).map_err(err)?;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => deferred.push((rel, target)),
                    _ => return Err("应用包链接终点不明确".into()),
                }
            }
            if deferred.is_empty() {
                return Ok(());
            }
            if prior == deferred.len() {
                break;
            }
            links = deferred;
        }
        Err("应用包有无法还原的链接链".into())
    }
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
        if entry_type.is_symlink() && tracker.bundle_links.is_some() {
            let to = entry
                .link_name()
                .map_err(|e| e.to_string())?
                .ok_or("应用包链接缺少目标")?;
            tracker.defer_bundle_link(&entry_path, to.into_owned())?;
            continue;
        }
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
    let app_dir = crate::installer::paths::portable_app_dir(app_id, custom_portable_dir);
    install_portable_tarball_into(installer_path, app_id, &app_dir, DEFAULT_EXTRACT_LIMITS)
}

pub fn install_portable_tarball_with_name(
    installer_path: &Path,
    app_id: &str,
    app_name: Option<&str>,
    custom_portable_dir: Option<&str>,
) -> Result<InstallOutcome, String> {
    let app_dir = crate::installer::paths::portable_app_dir(app_id, custom_portable_dir);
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
    install_portable_tarball_fixture(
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
    unpack_tarball_checked(installer_path, staging_dir, limits, false, false)
}

fn unpack_tarball_checked(
    installer_path: &Path,
    staging_dir: &Path,
    limits: ExtractLimits,
    strict: bool,
    bundle: bool,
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
    tracker.bundle_links = bundle.then(Vec::new);
    unpack_tar_entries(&mut archive, staging_dir, &mut tracker).map_err(|reason| {
        tracker.rollback();
        format!(
            "解压 {} 归档失败 (文件: {}): {}",
            kind,
            installer_path.display(),
            abort_message(&reason)
        )
    })?;

    if let Some(links) = tracker.bundle_links.take() {
        materialize_bundle_links(staging_dir, links)?;
    }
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
        standalone_policy(shortcut_policy),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已解压至便携目录: {app_dir:?}"
    )))
}

#[cfg(test)]
pub(crate) fn install_portable_tarball_fixture(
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
        fixture_policy(app_dir, shortcut_policy),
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
    let app_dir = crate::installer::paths::portable_app_dir(app_id, custom_portable_dir);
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
    install_portable_binary_entry(
        installer_path,
        shortcut_label,
        shortcut_label,
        app_dir,
        fixture_policy(app_dir, ShortcutPolicy::Never),
    )?;
    Ok(InstallOutcome::Installed(format!(
        "已安装单文件便携程序至: {app_dir:?}"
    )))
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
        standalone_policy(shortcut_policy),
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
) -> Result<PortableEntry, String> {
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

#[cfg(test)]
mod destination_tests {
    use super::*;
    use std::fs;

    fn stage(stage: &Path, config: bool) -> Result<(PathBuf, Option<PathBuf>), String> {
        let entry = stage.join("fixture.exe");
        fs::write(&entry, b"new program").unwrap();
        if config {
            fs::write(stage.join("config.yaml"), b"packaged default").unwrap();
        }
        Ok((stage.to_owned(), Some(entry)))
    }

    fn policy() -> StagingPolicy {
        StagingPolicy {
            host: yezi_assets::TargetHost::new(
                yezi_assets::DetectedOs::Windows,
                yezi_assets::DetectedArch::X86_64,
            ),
            shortcuts: ShortcutPolicy::Never,
            destination: DirectoryDestination::Fresh,
            journal: super::super::review::Previous::fixture(),
            validate: fixture_validate,
        }
    }

    #[test]
    fn replaced_program_or_manifest_cannot_acquire_the_staged_receipt() {
        for changed in ["fixture.exe", "lib/plugin.dll", YEZI_MANIFEST_FILE] {
            let workspace = yezi_net::test_support::private_tempdir();
            let id = "test/fixture";
            let root = workspace.path();
            #[cfg(unix)]
            let root = root.canonicalize().unwrap();
            let app = root.join(super::super::portable_dir_name(id));
            let entry = commit_portable_staging(&app, "fixture", id, policy(), |dir| {
                fs::create_dir(dir.join("lib")).unwrap();
                fs::write(dir.join("lib/plugin.dll"), b"plugin").unwrap();
                stage(dir, false)
            })
            .unwrap();
            let row:yezi_model::models::InstalledApp=serde_json::from_value(serde_json::json!({
                "app_id":id,"app_name":"fixture","install_path":entry.main,"version":"1","installed_at":1,
                "install_method":"portable_zip","install_scope":"yezi_portable","asset_name":"","asset_sha256":""
            })).unwrap();
            let attest = || super::super::protected::Files::attest(&app, &row, &entry.proof);
            attest().unwrap();
            let live = app.join(changed);
            let old = workspace.path().join("other");
            fs::rename(&live, &old).unwrap();
            fs::copy(&old, &live).unwrap();
            assert!(attest().is_err());
            assert_eq!(fs::read(live).unwrap(), fs::read(old).unwrap());
        }
    }

    #[test]
    fn late_fresh_target_is_not_promoted_to_an_upgrade() {
        let workspace = yezi_net::test_support::private_tempdir();
        let app = workspace.path().join("fixture");
        let result = commit_portable_staging(&app, "fixture", "test/fixture", policy(), |dir| {
            fs::create_dir(&app).unwrap();
            fs::write(app.join("user.bin"), b"independent data").unwrap();
            stage(dir, false)
        });
        assert!(result.is_err(), "{result:?}");
        assert_eq!(fs::read(app.join("user.bin")).unwrap(), b"independent data");
        assert!(!app.join("fixture.exe").exists());
        assert_eq!(fs::read_dir(workspace.path()).unwrap().count(), 1);
    }

    #[test]
    fn publication_cannot_replace_a_foreign_owner_even_with_matching_observations() {
        let workspace = yezi_net::test_support::private_tempdir();
        let app = workspace.path().join("acme-cli-fixture");
        commit_portable_staging(&app, "fixture", "acme-cli/fixture", policy(), |dir| {
            stage(dir, false)
        })
        .unwrap();
        // 清单核验和遍历文件之间目录已被换走，元数据快照完整地对应另一个应用。
        let upgrade = StagingPolicy {
            destination: fixture_destination(&app).unwrap(),
            ..policy()
        };
        let old = fs::read(app.join(YEZI_MANIFEST_FILE)).unwrap();
        let result = commit_portable_staging(&app, "fixture", "acme/cli-fixture", upgrade, |dir| {
            stage(dir, true)
        });
        assert!(result.is_err());
        assert_eq!(fs::read(app.join(YEZI_MANIFEST_FILE)).unwrap(), old);
        assert!(!app.join("config.yaml").exists());
    }

    #[test]
    fn new_payload_may_not_replace_unowned_config() {
        let workspace = yezi_net::test_support::private_tempdir();
        let app = workspace.path().join("fixture");
        commit_portable_staging(&app, "fixture", "test/fixture", policy(), |dir| {
            stage(dir, false)
        })
        .unwrap();
        fs::write(app.join("config.yaml"), b"user data").unwrap();
        let upgrade = StagingPolicy {
            destination: fixture_destination(&app).unwrap(),
            ..policy()
        };
        let result = commit_portable_staging(&app, "fixture", "test/fixture", upgrade, |dir| {
            stage(dir, true)
        });
        assert!(result.is_err(), "{result:?}");
        assert_eq!(fs::read(app.join("config.yaml")).unwrap(), b"user data");
        assert_eq!(fs::read_dir(workspace.path()).unwrap().count(), 1);
    }

    #[test]
    fn upgrade_carries_nonconflicting_content_and_keeps_original_backup() {
        let workspace = yezi_net::test_support::private_tempdir();
        let app = workspace.path().join("fixture");
        commit_portable_staging(&app, "fixture", "test/fixture", policy(), |dir| {
            stage(dir, false)
        })
        .unwrap();
        fs::write(app.join("user.bin"), b"user").unwrap();
        fs::create_dir(app.join("empty")).unwrap();
        let upgrade = StagingPolicy {
            destination: fixture_destination(&app).unwrap(),
            ..policy()
        };
        let result = commit_portable_staging(&app, "fixture", "test/fixture", upgrade, |dir| {
            stage(dir, true)
        });
        if cfg!(target_os = "macos") {
            assert!(result.unwrap_err().contains("ACL"));
            assert_eq!(fs::read(app.join("user.bin")).unwrap(), b"user");
            assert!(!app.join("config.yaml").exists());
            return;
        }
        let entry = result.unwrap();
        assert_eq!(entry.main, app.join("fixture.exe"));
        assert_eq!(fs::read(app.join("user.bin")).unwrap(), b"user");
        assert!(app.join("empty").is_dir());
        let backup = entry.backup.unwrap();
        assert_eq!(fs::read(backup.join("user.bin")).unwrap(), b"user");
        assert!(!backup.join("config.yaml").exists());
    }

    #[test]
    fn attested_existing_structure_needs_no_user_data_migration() {
        let workspace = tempfile::tempdir().unwrap();
        let promote = workspace.path().join("new");
        fs::create_dir_all(promote.join("lib/bin")).unwrap();
        let old = super::super::protected::Files::new(
            workspace.path().join("old"),
            BTreeMap::from([(PathBuf::from("lib/bin/program"), "owned".into())]),
        );
        let mut snapshot = Snapshot::from([
            (PathBuf::from("lib"), None),
            (PathBuf::from("lib/bin"), None),
            (PathBuf::from("lib/bin/program"), Some("owned".into())),
        ]);
        assert!(structural_only(&promote, &old, &snapshot));
        snapshot.insert("lib/config".into(), Some("user".into()));
        assert!(!structural_only(&promote, &old, &snapshot));
        snapshot.remove(Path::new("lib/config"));
        fs::create_dir(promote.join("other")).unwrap();
        snapshot.insert("other".into(), None);
        assert!(!structural_only(&promote, &old, &snapshot));
        snapshot.remove(Path::new("other"));
        fs::remove_dir(promote.join("lib/bin")).unwrap();
        assert!(!structural_only(&promote, &old, &snapshot));
    }

    #[cfg(unix)]
    #[test]
    fn linked_ancestor_cannot_create_missing_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let other = root.join("other");
        fs::create_dir(&other).unwrap();
        std::os::unix::fs::symlink(&other, root.join("alias")).unwrap();
        let target = root.join("alias/missing/fixture");
        assert!(commit_portable_staging(
            &target,
            "fixture",
            "test/fixture",
            policy(),
            |dir| stage(dir, false)
        )
        .is_err());
        assert!(!other.join("missing").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn single_top_directory_does_not_broaden_user_content_access() {
        use std::os::unix::fs::PermissionsExt;
        let workspace = tempfile::tempdir().unwrap();
        let app = workspace.path().canonicalize().unwrap().join("fixture");
        let id = "test/fixture";
        commit_portable_staging(&app, "fixture", id, policy(), |dir| stage(dir, false)).unwrap();
        let chmod = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap()
        };
        fs::create_dir(app.join("private")).unwrap();
        for dir in [&app, &app.join("private")] {
            chmod(dir, 0o700);
            fs::write(dir.join("settings"), b"user settings").unwrap();
            chmod(&dir.join("settings"), 0o644);
        }
        let upgrade = StagingPolicy {
            destination: fixture_destination(&app).unwrap(),
            ..policy()
        };
        let entry = commit_portable_staging(&app, "fixture", id, upgrade, |dir| {
            let promote = dir.join("version");
            fs::create_dir(&promote).unwrap();
            fs::create_dir(promote.join("private")).unwrap();
            chmod(&promote, 0o755);
            chmod(&promote.join("private"), 0o755);
            stage(&promote, false)
        })
        .unwrap();
        for rel in ["", "private", "settings", "private/settings"] {
            assert_eq!(
                fs::metadata(app.join(rel)).unwrap().permissions().mode() & 0o077,
                0,
                "{rel}"
            );
        }
        for rel in ["settings", "private/settings"] {
            assert_eq!(fs::read(app.join(rel)).unwrap(), b"user settings");
            assert_eq!(
                fs::metadata(entry.backup.as_ref().unwrap().join(rel))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o644
            );
        }
    }

    #[test]
    fn no_clobber_primitive_cannot_replace_even_an_empty_destination() {
        let workspace = tempfile::tempdir().unwrap();
        let src = workspace.path().join("stage");
        let occupied = workspace.path().join("target");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&occupied).unwrap();
        fs::write(src.join("new.bin"), b"new").unwrap();
        assert!(move_directory_without_replacement(&src, &occupied).is_err());
        assert!(src.join("new.bin").exists());
        assert_eq!(fs::read_dir(&occupied).unwrap().count(), 0);
    }

    #[test]
    fn two_matching_programs_are_not_claimed_as_one_entry() {
        let workspace = tempfile::tempdir().unwrap();
        let app = workspace.path().join("fixture");
        let result = commit_portable_staging(&app, "fixture", "test/fixture", policy(), |dir| {
            stage(dir, false)?;
            fs::create_dir(dir.join("bin")).unwrap();
            fs::write(dir.join("bin/fixture.exe"), b"another program").unwrap();
            Ok((dir.to_owned(), None))
        });
        assert!(result.is_err(), "{result:?}");
        assert!(!app.exists());
    }

    #[cfg(unix)]
    #[test]
    fn unknown_symbolic_link_blocks_upgrade_without_dropping_it() {
        let workspace = yezi_net::test_support::private_tempdir();
        let app = workspace.path().join("fixture");
        commit_portable_staging(&app, "fixture", "test/fixture", policy(), |dir| {
            stage(dir, false)
        })
        .unwrap();
        let link = app.join("unknown.link");
        std::os::unix::fs::symlink("absent", &link).unwrap();
        let upgrade = StagingPolicy {
            destination: fixture_destination(&app).unwrap(),
            ..policy()
        };
        let result = commit_portable_staging(&app, "fixture", "test/fixture", upgrade, |dir| {
            stage(dir, false)
        });
        let err = result.expect_err("unknown link must block upgrade");
        assert!(err.contains("unknown.link"), "{err}");
        assert_eq!(fs::read_link(link).unwrap(), Path::new("absent"));
    }
}
