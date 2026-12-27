//! A single-file install owns a specific object, not its containing directory.
mod elf_runtime;
mod macos_slices;
mod program;
#[cfg(windows)]
mod windows_access;
use super::{plan, portable};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

fn reason(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub(super) fn safe_component(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    let device = base
        .strip_prefix("LPT")
        .or_else(|| base.strip_prefix("COM"))
        .is_some_and(|n| {
            n.chars().count() == 1
                && n.contains([
                    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
                ])
        });
    !device
        && !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        )
        && !name.is_empty()
        && !name.ends_with([' ', '.'])
        && name.len() <= 255
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
}

pub(super) fn trusted_location(dir: &Path) -> Result<(), String> {
    if !dir.is_absolute()
        || dir.parent().is_none()
        || yezi_model::path_utils::is_windows_network_path(&dir.to_string_lossy())
        || dir
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        || yezi_scanner::scan_dirs::is_protected_system_scan_dir(&dir.to_string_lossy())
        || ["/usr", "/proc", "/dev", "/sys", "/run"]
            .iter()
            .any(|p| dir.starts_with(p))
        || plan::detect_external_pm(dir, None).is_some()
    {
        return Err("仅支持本地绝对目录，不能使用包管理器目录".into());
    }
    Ok(())
}

// Validate the destination policy before the first mkdir. Walk without following
// symlinks, retaining the parent handle until its child is open.
pub(super) fn ensure_dir(dir: &Path) -> Result<(), String> {
    trusted_location(dir)?;
    #[cfg(unix)]
    {
        use rustix::fs::{mkdirat, openat, Mode, OFlags, CWD};
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC;
        let mut parent = openat(CWD, "/", flags, Mode::empty()).map_err(reason)?;
        for component in dir.components() {
            match component {
                Component::RootDir => continue,
                Component::Normal(name) => {
                    parent = match openat(&parent, name, flags, Mode::empty()) {
                        Ok(fd) => fd,
                        Err(rustix::io::Errno::NOENT) => {
                            mkdirat(&parent, name, Mode::from_raw_mode(0o700)).map_err(reason)?;
                            openat(&parent, name, flags, Mode::empty()).map_err(reason)?
                        }
                        Err(err) => return Err(reason(err)),
                    };
                }
                _ => return Err("安装目录路径无效".into()),
            }
        }
    }
    #[cfg(windows)]
    let _pins = super::leftovers::pin_path(dir, true).map_err(reason)?;
    checked_dir(dir)
}

/// The directory itself must be a real directory. On Windows its ancestors may
/// be junctions or mounted folders (relocated profiles, Dev Drives); on Unix
/// every component is checked without following links.
pub(super) fn checked_dir(dir: &Path) -> Result<(), String> {
    trusted_location(dir)?;
    for (depth, p) in dir.ancestors().enumerate() {
        let m = fs::symlink_metadata(p).map_err(reason)?;
        #[cfg(windows)]
        if depth > 0 {
            if !fs::metadata(p).map_err(reason)?.is_dir() {
                return Err("目录包含非目录组件".into());
            }
            continue;
        }
        #[cfg(not(windows))]
        let _ = depth;
        if !m.is_dir() {
            return Err("目录包含链接或非目录组件".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if m.file_attributes() & 0x400 != 0 {
                return Err("目录包含重解析点".into());
            }
        }
    }
    Ok(())
}

fn check_name(name: &str, os: DetectedOs) -> Result<(), String> {
    if !safe_component(name)
        || name.starts_with(['.', '-', ' '])
        || (os == DetectedOs::Windows && !name.to_ascii_lowercase().ends_with(".exe"))
    {
        Err("请输入安全的单个程序文件名".into())
    } else {
        Ok(())
    }
}

/// Preview without creating directories. Even when the leaf is missing its
/// nearest existing ancestor must be a usable directory.
pub(super) fn check_install_dir(dir: &Path) -> Result<(), String> {
    check_install_dir_access(dir, true)
}

/// Portable installs stage and publish a subdirectory under the selected base.
pub(super) fn check_install_parent(dir: &Path) -> Result<(), String> {
    check_install_dir_access(dir, false)
}

fn check_install_dir_access(dir: &Path, writes_files: bool) -> Result<(), String> {
    #[cfg(not(windows))]
    let _ = writes_files;
    trusted_location(dir)?;
    for parent in dir.ancestors() {
        match fs::symlink_metadata(parent) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("无法检查 {}：{e}", parent.display())),
            Ok(_) if parent.parent().is_some() => {
                checked_dir(parent).map_err(|e| format!("不能使用 {}：{e}", parent.display()))?;
            }
            Ok(meta) if !meta.is_dir() => return Err("安装路径不是目录".into()),
            Ok(_) => {}
        }
        #[cfg(target_os = "macos")]
        {
            use rustix::fs::{access, Access};
            access(parent, Access::WRITE_OK | Access::EXEC_OK)
                .map_err(|e| format!("不能写入 {}：{e}", parent.display()))?;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
                FILE_FLAG_OPEN_REPARSE_POINT, READ_CONTROL,
            };
            // Request the rights used by staging and publication without creating a probe.
            let access = if writes_files && parent == dir {
                FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY
            } else {
                FILE_ADD_SUBDIRECTORY
            };
            File::options()
                .access_mode(access | READ_CONTROL)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(parent)
                .and_then(|directory| windows_access::check_creation_rights(&directory, access))
                .map_err(|e| format!("不能写入 {}：{e}", parent.display()))?;
        }
        return super::inplace::executable_destination(dir, TargetHost::current());
    }
    Err(format!("找不到 {} 所在的目录", dir.display()))
}

pub(super) fn check_shared_dir(dir: &Path) -> Result<(), String> {
    check_install_dir(dir).map_err(|e| format!("不能用 {} 作共享目录：{e}", dir.display()))
}

/// Where `file_name` goes in a shared directory. Nothing there is replaced.
fn shared_target(dir: &Path, file_name: &str, os: DetectedOs) -> Result<PathBuf, String> {
    check_name(file_name, os)?;
    checked_dir(dir)?;
    let target = dir.join(file_name);
    if plan::detect_external_pm(&target, None).is_some() {
        return Err("请使用原包管理器".into());
    }
    match fs::symlink_metadata(&target) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(target),
        Err(e) => Err(e.to_string()),
        Ok(_) => Err(format!(
            "共享目录里已经有 {file_name}，没有覆盖它。请先移走 {}，或换一个目录",
            target.display()
        )),
    }
}

fn digest(mut file: impl Read) -> Result<String, String> {
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).map_err(reason)?;
    Ok(hex::encode(hash.finalize()))
}

/// Stable across a same-volume rename, but not a copy or a change of permissions.
#[cfg(unix)]
pub fn proof(path: &Path) -> Result<String, String> {
    use rustix::fs::{open, Mode, OFlags};
    use std::os::unix::fs::MetadataExt;
    checked_dir(path.parent().ok_or("无父目录")?)?;
    let file = File::from(
        open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(reason)?,
    );
    let stamp = |m: &fs::Metadata| {
        (
            m.dev(),
            m.ino(),
            m.uid(),
            m.gid(),
            m.mode(),
            m.nlink(),
            m.len(),
            m.created().ok(),
            m.modified().ok(),
        )
    };
    let before = file.metadata().map_err(reason)?;
    if !before.is_file()
        || before.nlink() != 1
        || before.mode() & 0o6000 != 0
        || before.uid() != rustix::process::geteuid().as_raw()
    {
        return Err("目标不是独立的普通文件".into());
    }
    #[cfg(all(test, target_os = "linux"))]
    let _observation = super::offload_tests::observe_proof(path);
    let sha = digest((&file).take(before.len().saturating_add(1)))?;
    if stamp(&before) != stamp(&fs::symlink_metadata(path).map_err(reason)?) {
        return Err("文件已变化".into());
    }
    serde_json::to_string(&(stamp(&before), sha)).map_err(reason)
}

#[cfg(windows)]
pub fn proof(path: &Path) -> Result<String, String> {
    checked_dir(path.parent().ok_or("无父目录")?)?;
    super::leftovers::file_proof(path).map_err(reason)
}

/// SHA-256 part of a [`proof`]; equal for the same bytes at another identity.
pub(super) fn content_digest(proof: &str) -> Option<String> {
    serde_json::from_str::<(serde_json::Value, String)>(proof)
        .ok()
        .map(|(_, digest)| digest)
}

/// Cheap identity of a regular file: size, modification time and file ID.
/// A same-volume rename keeps it; any write or replacement changes it.
pub(super) fn observe(path: &Path) -> Result<String, String> {
    let meta = fs::symlink_metadata(path).map_err(reason)?;
    if !meta.is_file() {
        return Err("不是普通文件".into());
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let id = super::coordination::identity(path).map_err(reason)?;
    Ok(format!("{}:{modified}:{id}", meta.len()))
}

use super::{engine::InstallLockGuard, managed, pe_sniff, AssetKind};
use std::sync::{Arc, Mutex};
use yezi_assets::{DetectedArch, DetectedOs, TargetHost};
use yezi_db::Database;
use yezi_model::models::InstalledApp;

fn system_library(os: DetectedOs, name: &str) -> bool {
    match os {
        DetectedOs::Windows => {
            let name = name.to_ascii_lowercase();
            matches!(
                name.as_str(),
                "advapi32.dll"
                    | "avrt.dll"
                    | "bcrypt.dll"
                    | "bcryptprimitives.dll"
                    | "cabinet.dll"
                    | "cfgmgr32.dll"
                    | "combase.dll"
                    | "comctl32.dll"
                    | "comdlg32.dll"
                    | "crypt32.dll"
                    | "cryptbase.dll"
                    | "d2d1.dll"
                    | "d3d9.dll"
                    | "d3d11.dll"
                    | "d3d12.dll"
                    | "d3dcompiler_47.dll"
                    | "dbghelp.dll"
                    | "dcomp.dll"
                    | "dnsapi.dll"
                    | "dwmapi.dll"
                    | "dwrite.dll"
                    | "dxgi.dll"
                    | "gdi32.dll"
                    | "gdiplus.dll"
                    | "glu32.dll"
                    | "hid.dll"
                    | "imm32.dll"
                    | "iphlpapi.dll"
                    | "kernel32.dll"
                    | "kernelbase.dll"
                    | "mf.dll"
                    | "mfplat.dll"
                    | "mfreadwrite.dll"
                    | "msimg32.dll"
                    | "msvcrt.dll"
                    | "ncrypt.dll"
                    | "netapi32.dll"
                    | "normaliz.dll"
                    | "ntdll.dll"
                    | "ole32.dll"
                    | "oleacc.dll"
                    | "oleaut32.dll"
                    | "opengl32.dll"
                    | "powrprof.dll"
                    | "propsys.dll"
                    | "psapi.dll"
                    | "rpcrt4.dll"
                    | "secur32.dll"
                    | "setupapi.dll"
                    | "shcore.dll"
                    | "shell32.dll"
                    | "shlwapi.dll"
                    | "ucrtbase.dll"
                    | "urlmon.dll"
                    | "user32.dll"
                    | "userenv.dll"
                    | "uxtheme.dll"
                    | "version.dll"
                    | "winhttp.dll"
                    | "wininet.dll"
                    | "winmm.dll"
                    | "winspool.drv"
                    | "wintrust.dll"
                    | "wldap32.dll"
                    | "ws2_32.dll"
                    | "wsock32.dll"
                    | "wtsapi32.dll"
                    | "xinput1_4.dll"
            ) || ((name.starts_with("api-ms-win-") || name.starts_with("ext-ms-win-"))
                && safe_component(&name)
                && name.ends_with(".dll"))
        }
        DetectedOs::Linux => matches!(
            name,
            "libc.so.6"
                | "libm.so.6"
                | "libgcc_s.so.1"
                | "libstdc++.so.6"
                | "librt.so.1"
                | "libpthread.so.0"
                | "libdl.so.2"
                | "libresolv.so.2"
                | "libutil.so.1"
                | "ld-linux-x86-64.so.2"
                | "ld-linux-aarch64.so.1"
        ),
        DetectedOs::MacOS => {
            (name.starts_with("/usr/lib/") || name.starts_with("/System/Library/Frameworks/"))
                && !name.contains("/../")
        }
        _ => false,
    }
}

#[derive(Debug)]
pub(super) struct BinaryInspection {
    sha256: String,
}

/// Check the executable itself; extensions and a CLI subsystem alone aren't evidence.
pub(super) fn validate_binary(path: &Path, host: TargetHost) -> Result<BinaryInspection, String> {
    inspect_binary(path, host, None)
}

/// A full directory may carry private dependencies. The entry itself must
/// still be a valid executable for this host, not a library or an installer.
pub(super) fn validate_bundled_binary(
    path: &Path,
    root: &Path,
    host: TargetHost,
) -> Result<(), String> {
    inspect_binary(path, host, Some(root)).map(|_| ())
}

fn inspect_binary(
    path: &Path,
    host: TargetHost,
    bundle_root: Option<&Path>,
) -> Result<BinaryInspection, String> {
    let bundled = bundle_root.is_some();
    use object::{
        Architecture as A, BinaryFormat as F, Object, ObjectKind, ObjectSection, ObjectSegment,
        ReadCache, ReadRef, SectionKind,
    };
    use DetectedArch as H;
    let file = File::open(path).map_err(reason)?;
    let meta = file.metadata().map_err(reason)?;
    if !meta.is_file() {
        return Err("程序入口不是普通文件".into());
    }
    let file_len = meta.len();
    // Parse headers and entry segments on demand via `ReadCache` (safe I/O,
    // no `unsafe` mmap and no whole-file allocation), then stream SHA-256.
    let cache = ReadCache::new(file);
    let (offset, size) = if host.os == DetectedOs::MacOS {
        macos_slices::slice_range(&cache, host)?.unwrap_or((0, file_len))
    } else {
        (0, file_len)
    };
    let sub = macos_slices::SubReadRef::new(&cache, offset, size);
    let obj = object::File::parse(sub).map_err(|e| format!("无法识别有效程序：{e}"))?;
    let arch = match obj.architecture() {
        A::X86_64 => H::X86_64,
        A::Aarch64 => H::Aarch64,
        A::I386 => H::X86,
        A::Riscv64 => H::Riscv64,
        A::PowerPc64 => H::Ppc64le,
        A::S390x => H::S390x,
        A::LoongArch64 => H::Loongarch64,
        _ => return Err("程序系统或架构不匹配".into()),
    };
    if !(arch == host.arch || host.supports_guest(arch))
        || !matches!(
            (host.os, obj.format()),
            (DetectedOs::Linux, F::Elf)
                | (DetectedOs::MacOS, F::MachO)
                | (DetectedOs::Windows, F::Pe)
        )
    {
        return Err("程序系统或架构不匹配".into());
    }
    let has_pie = match &obj {
        object::File::Elf32(file) => elf_runtime::inspect(file, host)?,
        object::File::Elf64(file) => elf_runtime::inspect(file, host)?,
        _ => false,
    };
    if host.os == DetectedOs::Linux {
        let head = cache.read_bytes_at(0, 16.min(file_len)).unwrap_or(&[]);
        if !matches!(head.get(7), Some(0 | 3)) || head.get(8..11) == Some(b"AI\x02") {
            return Err("无法确认 Linux 程序的运行环境".into());
        }
    }
    if host.os == DetectedOs::Windows {
        let check = pe_sniff::inspect_exe_file(path);
        if !check.is_pe
            || check.has_installer_signature()
            || !matches!(
                check.subsystem,
                pe_sniff::PeSubsystem::Cui | pe_sniff::PeSubsystem::Gui
            )
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
            || (!bundled
                && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                    let stem = s.to_ascii_lowercase();
                    yezi_assets::single::is_uninstaller(&stem)
                        || yezi_assets::single::has_explicit_installer_keyword(&stem)
                }))
        {
            return Err("安装器或非应用程序不能作为程序入口".into());
        }
        if bundled {
            let headers_valid = match &obj {
                object::File::Pe32(pe) => valid_portable_pe(pe, file_len, false),
                object::File::Pe64(pe) => valid_portable_pe(pe, file_len, true),
                _ => false,
            };
            if !headers_valid {
                return Err("PE 程序头或入口布局无效".into());
            }
        }
    }
    let pie = host.os == DetectedOs::Linux && obj.kind() == ObjectKind::Dynamic && has_pie;
    if !(obj.kind() == ObjectKind::Executable || pie)
        || obj.entry() == 0
        || !obj.segments().any(|segment| {
            let (off, size) = segment.file_range();
            let base = if obj.format() == F::MachO {
                off
            } else {
                segment.address()
            };
            segment.permissions().executable()
                && obj.entry().checked_sub(base).is_some_and(|n| n < size)
                && segment.data().is_ok()
        })
        || (obj.format() != F::Elf
            && !obj.sections().any(|s| {
                s.kind() == SectionKind::Text
                    && s.file_range().is_some_and(|(off, size)| {
                        let start = if obj.format() == F::MachO {
                            off
                        } else {
                            s.address()
                        };
                        obj.entry().checked_sub(start).is_some_and(|n| n < size) && s.data().is_ok()
                    })
            }))
    {
        return Err("无法确认有效可执行入口".into());
    }
    // ELF and Mach-O dependency resolution is left to the loader: RPATH
    // layouts, private library directories and centrally installed runtimes
    // vary too much for a static graph to decide whether a program runs.
    // A full directory carries its own dependencies; the loader, not a static
    // import graph, decides whether they resolve. For a single file the
    // non-system imports are logged once at debug level.
    if !bundled {
        let mut non_system = Vec::new();
        for import in obj.import_libraries().into_iter().flatten().flatten() {
            let name = String::from_utf8_lossy(import.name());
            if !system_library(host.os, &name) {
                non_system.push(name.into_owned());
            }
        }
        if !non_system.is_empty() {
            log::debug!(
                target: "installer",
                "single-file program {} imports non-system libraries: {}",
                path.display(),
                non_system.join(", ")
            );
        }
    }
    drop(obj);
    drop(cache);
    let sha256 = digest(File::open(path).map_err(reason)?)?;
    Ok(BinaryInspection { sha256 })
}

fn valid_portable_pe<'a, Pe: object::read::pe::ImageNtHeaders, R: object::ReadRef<'a>>(
    pe: &object::read::pe::PeFile<'a, Pe, R>,
    byte_count: u64,
    wide: bool,
) -> bool {
    use object::{
        endian::LittleEndian as LE,
        pe::{IMAGE_FILE_EXECUTABLE_IMAGE, IMAGE_FILE_MACHINE_I386},
        read::pe::ImageOptionalHeader,
    };
    let nt = pe.nt_headers();
    let opt = nt.optional_header();
    let coff = nt.file_header();
    let file_align = opt.file_alignment();
    let section_align = opt.section_alignment();
    let headers = opt.size_of_headers();
    let image = opt.size_of_image();
    let entry = opt.address_of_entry_point();
    if !coff
        .characteristics
        .get(LE)
        .contains(IMAGE_FILE_EXECUTABLE_IMAGE)
        || wide == (coff.machine.get(LE) == IMAGE_FILE_MACHINE_I386)
        || !file_align.is_power_of_two()
        || !section_align.is_power_of_two()
        || section_align < file_align
        || (section_align < 4096 && section_align != file_align)
        || (section_align >= 4096 && !(512..=65536).contains(&file_align))
        || headers == 0
        || u64::from(headers) > byte_count
        || !headers.is_multiple_of(file_align)
        || image < headers
        || !image.is_multiple_of(section_align)
        || opt.image_base() == 0
        || !opt.image_base().is_multiple_of(65536)
        || entry < headers
        || entry >= image
    {
        return false;
    }
    pe.section_table().iter().all(|section| {
        let offset = section.pointer_to_raw_data.get(LE);
        let len = section.size_of_raw_data.get(LE);
        let addr = section.virtual_address.get(LE);
        let used = len.max(section.virtual_size.get(LE));
        addr.is_multiple_of(section_align)
            && addr.checked_add(used).is_some_and(|end| end <= image)
            && (len == 0
                || (offset >= headers
                    && offset.is_multiple_of(file_align)
                    && u64::from(offset)
                        .checked_add(u64::from(len))
                        .is_some_and(|end| end <= byte_count)))
    })
}

pub(super) fn archive_entry(
    root: &Path,
    docs: &mut Vec<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    let mut main = None;
    let mut multiple = false;
    for item in fs::read_dir(root).map_err(reason)? {
        let item = item.map_err(reason)?;
        if !item.file_type().map_err(reason)?.is_file() {
            multiple = true;
            continue;
        }
        let path = item.path();
        if super::inplace::is_document(&path)
            && !program::is_program(&path, &item.file_name().to_string_lossy())?
        {
            docs.push(path);
        } else if main.replace(path).is_some() {
            multiple = true;
        }
    }
    Ok(if multiple { None } else { main })
}

#[cfg(unix)]
fn move_new(src: &Path, dst: &Path, expected: &str) -> io::Result<()> {
    super::protected::relocate(src, dst, expected).map_err(io::Error::other)
}

#[cfg(windows)]
fn move_new(src: &Path, dst: &Path, expected: &str) -> io::Result<()> {
    portable::rename_with_retry_using(src, dst, |from, to| {
        super::leftovers::quarantine_file(from, to, expected)
    })
}

fn copy_new(src: &Path, dst: &Path) -> Result<File, String> {
    let mut out = File::create_new(dst).map_err(reason)?;
    io::copy(&mut File::open(src).map_err(reason)?, &mut out).map_err(reason)?;
    out.sync_all().map_err(reason)?;
    Ok(out)
}

pub(super) struct Deployment {
    pub app: InstalledApp,
    pub source: PathBuf,
    pub kind: AssetKind,
    pub host: TargetHost,
    pub data_dir: PathBuf,
    pub db: Arc<Mutex<Database>>,
    pub guard: InstallLockGuard,
    pub revision: i64,
    /// A fresh install replaces this app's record, which inventory found
    /// missing when the install began (the revision pins that same record).
    pub replaces_missing: bool,
    pub destination: Destination,
}

pub(super) enum Destination {
    /// The app's own directory. An archive with more than one program file is
    /// left to directory extraction.
    Fresh { app_dir: PathBuf },
    /// A directory used by other programs too: only the program goes in.
    Shared { dir: PathBuf },
    Upgrade {
        target: PathBuf,
        instance: yezi_db::lifecycle::Installation,
    },
}

fn private_stage(parent: &Path) -> Result<tempfile::TempDir, String> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix(".yezi-").tempdir_in(parent).map_err(reason)
}

/// The directory may have acquired user files since planning. Once staging
/// starts its private directory must be the only entry until publication.
pub(super) fn check_fresh_dir(dir: &Path, stage: Option<&Path>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(reason)? {
        if Some(entry.map_err(reason)?.path().as_path()) != stage {
            return Err("目标目录已存在其他内容，请选择其他便携父目录".into());
        }
    }
    Ok(())
}

impl Deployment {
    pub(super) fn deploy(mut self, requested_update: bool) -> Result<Option<InstalledApp>, String> {
        let material = self.data_dir.join("single-file");
        ensure_dir(&material)?;
        let stage = private_stage(&material)?;
        if !safe_component(&self.app.asset_name) {
            return Err("资产名不安全".into());
        }
        let source = stage.path().join(&self.app.asset_name);
        copy_new(&self.source, &source)?;
        if digest(File::open(&source).map_err(reason)?)? != self.app.asset_sha256 {
            return Err("下载资产已变化".into());
        }
        let mut docs = Vec::new();
        let image = if self.kind == AssetKind::PortableBinary {
            source
        } else {
            let root = portable::unpack_single(&source, &self.kind, &stage.path().join("unpack"))?;
            match archive_entry(&root, &mut docs)? {
                Some(image) => image,
                None if matches!(self.destination, Destination::Fresh { .. }) => return Ok(None),
                None => program::find(&root, self.host)?,
            }
        };
        let inspection = validate_binary(&image, self.host)?;
        let mut live = None;
        let target = match &self.destination {
            Destination::Upgrade { target, instance } => {
                if instance.layout != "single_file"
                    || !matches!(instance.ownership.as_str(), "external" | "yezi")
                {
                    return Err("原程序没有可信的单文件凭据，请先重新核对并纳管".into());
                }
                // The program may have updated itself since the last receipt.
                // Replace whatever regular file is at the bound path now.
                live = Some(proof(target).map_err(|e| format!("原程序不是可替换的普通文件：{e}"))?);
                self.app.install_scope = Some(if instance.ownership == "external" {
                    super::InstallScope::ExternalInplace
                } else {
                    super::InstallScope::YeziPortable
                });
                target.clone()
            }
            Destination::Shared { dir } => {
                let name = program::file_name(&image, &self.app.app_id, self.host.os)?;
                ensure_dir(dir)?;
                shared_target(dir, &name, self.host.os)?
            }
            Destination::Fresh { app_dir } => {
                let name = program::file_name(&image, &self.app.app_id, self.host.os)?;
                self.guard.lock_path(app_dir)?;
                self.guard.invalidate()?;
                super::inplace::executable_destination(app_dir, self.host)?;
                ensure_dir(app_dir)?;
                check_fresh_dir(app_dir, None)?;
                app_dir.join(name)
            }
        };
        self.guard.lock_path(&target)?;
        self.guard.invalidate()?;
        let parent = target.parent().ok_or("目标缺少目录")?;
        checked_dir(parent)?;
        super::inplace::executable_destination(parent, self.host)?;
        if self.host.os == DetectedOs::Windows
            && !target
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        {
            return Err("Windows 程序必须使用 .exe 扩展名".into());
        }
        self.app.install_path = target.to_str().ok_or("目标路径无效")?.to_string();
        let mut id = [0u8; 16];
        getrandom::fill(&mut id).map_err(reason)?;
        let operation = hex::encode(id);
        let documents = material.join(&operation);
        if !docs.is_empty() {
            fs::create_dir(&documents).map_err(reason)?;
            for doc in docs {
                copy_new(
                    &doc,
                    &documents.join(doc.file_name().ok_or("文档名称无效")?),
                )?;
            }
        }
        let stage = private_stage(parent)?;
        let new = stage.path().join("program");
        let prior = match &self.destination {
            Destination::Upgrade { instance, .. } => Some(instance),
            Destination::Fresh { .. } | Destination::Shared { .. } => None,
        };
        let staged = copy_new(&image, &new)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if prior.is_some() {
                fs::symlink_metadata(&target)
                    .map_err(reason)?
                    .permissions()
                    .mode()
                    & 0o777
            } else {
                0o755
            };
            staged
                .set_permissions(fs::Permissions::from_mode(mode | 0o100))
                .map_err(reason)?;
        }
        staged.sync_all().map_err(reason)?;
        drop(staged);
        if digest(File::open(&new).map_err(reason)?)? != inspection.sha256 {
            return Err("暂存程序校验失败".into());
        }
        let expected = proof(&new)?;
        let db = || self.db.lock().map_err(reason);
        let id = &self.app.app_id;
        let backup = stage.path().join("previous");
        let original = live.as_deref();
        let instance = prior.map_or(&operation, |i| &i.installation_id);
        let generation = prior.map_or(1, |i| i.generation);
        let owner = prior.map_or("yezi", |i| &i.ownership);
        let kind = if prior.is_some() {
            "single_upgrade"
        } else {
            "single_install"
        };
        // `InvalidQuery` only signals a conflict; its reason is kept here so
        // the user sees what changed rather than a database message.
        let conflict = std::cell::RefCell::new(None::<String>);
        let refuse = |reason: String| {
            *conflict.borrow_mut() = Some(reason);
            Err(rusqlite::Error::InvalidQuery)
        };
        let check = |db: &Database| {
            if db.installation_revision(id)? != self.revision {
                return refuse("此应用的安装记录在安装期间发生了变化，请刷新后重试".into());
            }
            for other in db.get_managed_records()? {
                if other.app_id == *id {
                    let replaceable = match prior {
                        Some(_) => other.install_path == self.app.install_path,
                        None => self.replaces_missing,
                    };
                    if !replaceable {
                        return refuse("此应用已有安装记录，请刷新后改为更新".into());
                    }
                } else if other.install_path.to_lowercase() == self.app.install_path.to_lowercase()
                {
                    return refuse(format!(
                        "目标位置已登记为 {} 的程序，请换一个文件名或位置：{}",
                        other.app_name, self.app.install_path
                    ));
                }
            }
            if let Some(previous) = prior {
                if db.installation(id)? != *previous {
                    return refuse("原安装记录已变化，请刷新后重试".into());
                }
            }
            Ok(())
        };
        let explain = |e: rusqlite::Error, context: &str| -> String {
            conflict
                .borrow_mut()
                .take()
                .unwrap_or_else(|| format!("{context}：{e}"))
        };
        let before = {
            let conn = db()?;
            let before = super::activity::Before::read(&conn, id).map_err(reason)?;
            conn.durable(||{
                check(&conn)?;
                let snapshot=serde_json::json!({"app":self.app,"previous":conn.get_managed_record(id)?,"old_proof":original,"backup":backup,"stage":new,"new_proof":expected,"documents":documents}).to_string();
                conn.exec_write("INSERT INTO lifecycle_operations(id,app_id,installation_id,generation,kind,snapshot,status) VALUES(?1,?2,?3,?4,?5,?6,'pending')",
                    rusqlite::params![operation,id,instance,generation,kind,snapshot])?;
                Ok(())
            }).map_err(|e| explain(e, "无法登记安装意图，存储不可用"))?;
            before
        };
        // Never recursively clean a stage after moving in a user's file.
        let stage = stage.keep();
        let finish = |status: &str| -> Result<(), String> {
            let conn = db()?;
            conn.durable(|| {
                conn.exec_write(
                    "UPDATE lifecycle_operations SET status=?1 WHERE id=?2",
                    [status, &operation],
                )?;
                // Until this transition startup owns the history via the
                // committed operation and its snapshot.
                if status == "done" {
                    before.record(&conn, &self.app, requested_update);
                }
                Ok(())
            })
            .map_err(reason)?;
            Ok(())
        };
        let change = || -> Result<(), String> {
            checked_dir(parent)?;
            if matches!(self.destination, Destination::Fresh { .. }) {
                check_fresh_dir(parent, Some(&stage))?;
            }
            if let Some(old) = original {
                move_new(&target, &backup, old).map_err(reason)?;
            }
            move_new(&new, &target, &expected).map_err(reason)?;
            if proof(&target)? != expected {
                return Err("落盘程序已变化".into());
            }
            let conn = db()?;
            conn.durable(||{
                check(&conn)?;
                if prior.is_some(){managed::record_upgrade(&conn,&self.app)?}
                else{managed::record_installed(&conn,&self.app)?}
                if conn.exec_write("UPDATE installation_instances SET installation_id=?1, layout='single_file',ownership=?4,file_proof=?2 WHERE app_id=?3",
                    rusqlite::params![instance,expected,id,owner])?!=1 {return Err(rusqlite::Error::QueryReturnedNoRows);}
                conn.exec_write("UPDATE lifecycle_operations SET status='committed' WHERE id=?1",[&operation])?;
                Ok(())
            }).map_err(|e| explain(e, "无法保存安装记录"))
        };
        if let Err(err) = change() {
            let rollback = || -> Result<(), String> {
                if proof(&target).ok().as_ref() == Some(&expected) {
                    move_new(&target, &new, &expected).map_err(reason)?;
                }
                if let Some(old) = original {
                    if proof(&target).as_deref().ok() != Some(old) {
                        move_new(&backup, &target, old).map_err(reason)?;
                    }
                }
                if proof(&new)? != expected {
                    return Err("待核对".into());
                }
                fs::remove_file(&new).map_err(reason)?;
                fs::remove_dir(&stage).map_err(reason)
            };
            if rollback().is_err() {
                let _ = finish("needs_review");
                return Err(format!(
                    "{err}；请核对 {} 与恢复目录 {}",
                    target.display(),
                    stage.display()
                ));
            }
            let _ = finish("rolled_back");
            return Err(format!("{err}；本次安装已撤销"));
        }
        if let Some(old) = original {
            if proof(&backup).as_deref().ok() != Some(old) || fs::remove_file(&backup).is_err() {
                let _ = finish("needs_review");
                return Err(format!("升级已完成，旧副本待核对：{}", backup.display()));
            }
        }
        if fs::remove_dir(&stage).is_err() || finish("done").is_err() {
            return Err(format!(
                "安装已完成，暂存目录或操作记录待核对：{}",
                stage.display()
            ));
        }
        Ok(Some(self.app))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn managed_programs_use_the_same_location_policy_for_install_and_removal() {
        for dir in ["/var/home/owner/.local/bin", "/opt/owner/bin"] {
            assert!(trusted_location(Path::new(dir)).is_ok(), "{dir}");
        }
        for dir in ["/usr/bin", "/proc/self", "/etc/bin"] {
            assert!(trusted_location(Path::new(dir)).is_err(), "{dir}");
        }
    }

    #[test]
    fn fresh_portable_directory_stays_private_until_publication() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        check_fresh_dir(dir, None).unwrap();
        let stage = private_stage(dir).unwrap();
        check_fresh_dir(dir, Some(stage.path())).unwrap();
        let settings = dir.join("settings.ini");
        fs::write(&settings, b"mine").unwrap();
        assert!(check_fresh_dir(dir, Some(stage.path())).is_err());
        drop(stage);
        assert!(check_fresh_dir(dir, None).is_err());
        assert_eq!(fs::read(settings).unwrap(), b"mine");
    }

    #[test]
    fn a_shared_directory_refuses_unsafe_names_and_never_replaces_a_file() {
        let root = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let dir = root.path().canonicalize().unwrap();
        #[cfg(not(unix))]
        let dir = root.path().to_owned();
        let target = dir.join("jg.exe");
        assert!(shared_target(&dir, "jg", DetectedOs::Windows).is_err());
        assert!(shared_target(&dir, "jg", DetectedOs::Linux).is_ok());
        let free = shared_target(&dir, "jg.exe", DetectedOs::Windows).unwrap();
        assert_eq!(free, target);
        for name in [
            "",
            "../jg.exe",
            r"..\jg.exe",
            "/tmp/a.exe",
            "CON.exe",
            "lpt3.txt",
            "AUX .exe",
            "a:b.exe",
            "x.exe ",
            "x.exe.",
            "x\n.exe",
        ] {
            assert!(
                shared_target(&dir, name, DetectedOs::Windows).is_err(),
                "{name}"
            );
        }
        fs::write(&target, b"user").unwrap();
        let err = shared_target(&dir, "jg.exe", DetectedOs::Windows).unwrap_err();
        assert!(err.contains("已经有 jg.exe"), "{err}");
        assert_eq!(fs::read(&target).unwrap(), b"user");

        // Checked before the download; a missing directory is not created yet.
        let missing = dir.join("bin");
        check_shared_dir(&missing).unwrap();
        assert!(!missing.exists());
        for refused in [&target, Path::new("bin"), &dir.join("scoop/shims")] {
            assert!(check_shared_dir(refused).is_err(), "{}", refused.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn proof_rejects_hardlinks_and_symlinked_ancestors() {
        let root = tempfile::tempdir().unwrap();
        let canonical = root.path().canonicalize().unwrap();
        let bin = canonical.join("bin");
        fs::create_dir(&bin).unwrap();
        let target = bin.join("tool");
        fs::write(&target, b"static").unwrap();
        let original = proof(&target).unwrap();
        let alias = canonical.join("alias");
        std::os::unix::fs::symlink(&bin, &alias).unwrap();
        assert!(proof(&alias.join("tool")).is_err());
        let copy = bin.join("copy");
        fs::copy(&target, &copy).unwrap();
        assert_ne!(proof(&copy).unwrap(), original);
        fs::hard_link(&target, bin.join("duplicate")).unwrap();
        assert!(proof(&target).is_err());
    }
}
