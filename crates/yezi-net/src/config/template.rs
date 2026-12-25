//! 用户配置目录的 `yezi.toml`：缺失时创建，已有文件只补入缺少的字段。
//! 段头直接生效，字段写成注释：启用一项只需去掉一处注释符，没启用的项继续跟随默认值。

use super::{
    config_missing, external_config_path, override_guard, push_startup_warning, ProjectConfig,
    CONFIG_FILE, EMBEDDED_CONFIG, LEGACY_CONFIG_FILE,
};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

mod recovery;
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
mod unix_metadata;

const USER_CONFIG_HEADER: &str = "\
# YeZi 用户配置 (User Configuration)
# 要修改某一项，去掉那一行开头的 `# `，改好后重启应用。
# 仍是注释的配置项使用默认值，并随版本更新。
# 新版本增加的配置项会以注释形式自动补进本文件，已有内容不会改动。
";

/// 段头也是注释的旧模板的开头说明。
const LEGACY_USER_CONFIG_HEADER: &str = "\
# YeZi 用户覆写配置 (User Override Configuration)
# 取消对应配置段与字段前的 `# ` 注释并重启即可覆写默认值；
# 保持注释状态的配置项始终沿用应用内置基线（随版本更新自动生效）。
";

fn bracket_delta(line: &str) -> i32 {
    let mut depth = 0;
    let mut in_quotes = false;
    let mut escaped = false;
    for ch in line.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => break,
            '[' if !in_quotes => depth += 1,
            ']' if !in_quotes => depth -= 1,
            _ => {}
        }
    }
    depth
}

/// 一个可覆写字段：`lines` 是它在内置配置中的说明与赋值原文。
struct Field<'a> {
    key: &'a str,
    lines: Vec<&'a str>,
}

struct Section<'a> {
    name: &'a str,
    fields: Vec<Field<'a>>,
}

/// 识别 `[段名]`，允许行尾带注释。
fn section_header(line: &str) -> Option<&str> {
    let (name, rest) = line.strip_prefix('[')?.split_once(']')?;
    let rest = rest.trim_start();
    (rest.is_empty() || rest.starts_with('#')).then(|| name.trim())
}

fn assigned_key(line: &str) -> Option<&str> {
    line.split_once('=').map(|(key, _)| key.trim())
}

/// 列出内置配置中可覆写的字段，剔除 `[compile_locks]` 与已锁定的段和字段。
fn overridable_sections<'a>(embedded: &'a str, locked: &[String]) -> Vec<Section<'a>> {
    let mut sections: Vec<Section> = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    let mut lines = embedded.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if line.is_empty() {
            pending.clear();
        } else if line.starts_with('#') {
            pending.push(line);
        } else if let Some(name) = section_header(line) {
            pending.clear();
            sections.push(Section {
                name,
                fields: Vec::new(),
            });
        } else if let Some(key) = assigned_key(line) {
            let mut field = Field {
                key,
                lines: std::mem::take(&mut pending),
            };
            field.lines.push(line);
            let mut depth = bracket_delta(line);
            while depth > 0 {
                let Some(next) = lines.next() else { break };
                depth += bracket_delta(next);
                field.lines.push(next);
            }
            if let Some(section) = sections.last_mut() {
                if !override_guard::is_path_locked(locked, &format!("{}.{key}", section.name)) {
                    section.fields.push(field);
                }
            }
        }
    }
    sections.retain(|section| section.name != "compile_locks" && !section.fields.is_empty());
    sections
}

fn render_commented(fields: &[&Field], eol: &str) -> String {
    let mut out = String::new();
    for line in fields.iter().flat_map(|field| &field.lines) {
        if !line.starts_with('#') {
            out.push_str("# ");
        }
        out.push_str(line);
        out.push_str(eol);
    }
    out
}

/// 用户文件里的一段。段头被注释时，它下面的注释字段仍算在这一段。
struct Region<'a> {
    name: &'a str,
    active: bool,
    commented_keys: Vec<&'a str>,
    /// 最后一项内容之后的行号。新字段插在这里，不会隔开下一段前面的注释。
    end: usize,
}

fn scan_regions<'a>(lines: &[&'a str], sections: &[Section]) -> Vec<Region<'a>> {
    let mut regions: Vec<Region> = Vec::new();
    let mut commented_depth = 0;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        let active = !line.starts_with('#');
        let text = line.trim_start_matches('#').trim();
        if active {
            commented_depth = 0;
        } else if commented_depth > 0
            && assigned_key(text).is_none()
            && section_header(text).is_none()
        {
            commented_depth += bracket_delta(text);
            if let Some(region) = regions.last_mut() {
                region.end = index + 1;
            }
            continue;
        }
        let known = |name: &str| sections.iter().find(|section| section.name == name);
        if let Some(name) = section_header(text).filter(|name| active || known(name).is_some()) {
            regions.push(Region {
                name,
                active,
                commented_keys: Vec::new(),
                end: index + 1,
            });
            continue;
        }
        let Some(region) = regions.last_mut() else {
            continue;
        };
        if active {
            if !text.is_empty() {
                region.end = index + 1;
            }
        } else if let Some(key) = assigned_key(text).filter(|key| {
            known(region.name)
                .is_some_and(|section| section.fields.iter().any(|field| field.key == *key))
        }) {
            region.commented_keys.push(key);
            region.end = index + 1;
            // Only an array value can continue onto the next commented line.
            commented_depth = text
                .split_once('=')
                .filter(|(_, v)| v.trim_start().starts_with('['))
                .map_or(0, |(_, value)| bracket_delta(value));
        }
    }
    regions
}

/// 空段不含任何设置，比较时忽略。
pub(super) fn without_empty_tables(table: toml::Table) -> toml::Table {
    table
        .into_iter()
        .filter_map(|(key, value)| match value {
            toml::Value::Table(inner) => {
                let inner = without_empty_tables(inner);
                (!inner.is_empty()).then_some((key, toml::Value::Table(inner)))
            }
            value => Some((key, value)),
        })
        .collect()
}

/// 把 `embedded` 中可覆写而 `content` 里没有的字段以注释补入，只插入新行，不改动已有内容。
/// 没有可补的字段，或无法保证设置不变时返回 `None`。
pub(super) fn add_missing_fields(
    content: &str,
    embedded: &str,
    locked: &[String],
) -> Option<String> {
    let settings: toml::Table = toml::from_str(content).ok()?;
    let sections = overridable_sections(embedded, locked);
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let regions = scan_regions(&lines, &sections);
    let eol = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    let mut inserts: Vec<(usize, String)> = Vec::new();
    let mut new_sections = String::new();
    for section in &sections {
        let mut path = section.name.split('.');
        let set = path
            .next()
            .and_then(|first| settings.get(first))
            .and_then(|value| path.try_fold(value, |value, key| value.get(key)));
        let missing: Vec<&Field> = section
            .fields
            .iter()
            .filter(|field| {
                set.and_then(|value| value.get(field.key)).is_none()
                    && !regions.iter().any(|region| {
                        region.name == section.name && region.commented_keys.contains(&field.key)
                    })
            })
            .collect();
        if missing.is_empty() {
            continue;
        }
        let block = render_commented(&missing, eol);
        let region = regions
            .iter()
            .filter(|region| region.name == section.name)
            .max_by_key(|region| region.active);
        match region {
            Some(region) => inserts.push((region.end, block)),
            // 用内联表或点分键写过的段不能再加段头，否则整个文件无法解析。
            None => {
                let header = format!("{eol}[{}]{eol}", section.name);
                if toml::from_str::<toml::Table>(&format!("{content}{header}")).is_ok() {
                    new_sections.push_str(&header);
                    new_sections.push_str(&block);
                }
            }
        }
    }
    if inserts.is_empty() && new_sections.is_empty() {
        return None;
    }
    // 排在末尾那一段的字段之后，避免把它们隔到新段里。
    if !new_sections.is_empty() {
        inserts.push((lines.len(), new_sections));
    }

    let mut out = String::with_capacity(content.len());
    for index in 0..=lines.len() {
        for (_, block) in inserts.iter().filter(|(at, _)| *at == index) {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(eol);
            }
            out.push_str(block);
        }
        out.push_str(lines.get(index).copied().unwrap_or_default());
    }
    // 多行字符串里也可能出现形似段头的文字，插入后设置有变就放弃。
    let updated: toml::Table = toml::from_str(&out).ok()?;
    (without_empty_tables(updated) == without_empty_tables(settings)).then_some(out)
}

/// 去掉旧模板段头的注释符，使启用一项只需去掉一处注释符。会改变现有设置的段头保持原样；
/// 全部生效后，开头的旧说明一并换成现在的说明。
pub(super) fn activate_section_headers(content: &str, embedded: &str, locked: &[String]) -> String {
    let Ok(settings) = toml::from_str(content).map(without_empty_tables) else {
        return content.to_string();
    };
    let sections = overridable_sections(embedded, locked);
    let mut lines: Vec<&str> = content.split_inclusive('\n').collect();
    let mut all_active = true;
    for index in 0..lines.len() {
        let original = lines[index];
        let Some(header) = original.strip_prefix("# ").filter(|line| {
            section_header(line.trim_end())
                .is_some_and(|name| sections.iter().any(|section| section.name == name))
        }) else {
            continue;
        };
        lines[index] = header;
        let unchanged = toml::from_str(&lines.concat())
            .is_ok_and(|updated| without_empty_tables(updated) == settings);
        if !unchanged {
            lines[index] = original;
            all_active = false;
        }
    }
    let updated = lines.concat();
    for eol in ["\n", "\r\n"] {
        let legacy = LEGACY_USER_CONFIG_HEADER.replace('\n', eol);
        let bom = if updated.starts_with('\u{feff}') {
            "\u{feff}"
        } else {
            ""
        };
        if let Some(rest) = updated[bom.len()..]
            .strip_prefix(&legacy)
            .filter(|_| all_active)
        {
            return bom.to_owned() + &USER_CONFIG_HEADER.replace('\n', eol) + rest;
        }
    }
    updated
}

pub(super) fn render_user_config_template(embedded: &str, locked: &[String]) -> String {
    add_missing_fields(USER_CONFIG_HEADER, embedded, locked)
        .unwrap_or_else(|| USER_CONFIG_HEADER.to_string())
}

pub(super) fn warn_user_config_io(op: &str, path: &Path, err: &std::io::Error) {
    push_startup_warning(format!(
        "user config {} failed path='{}' reason={}",
        op,
        path.display(),
        crate::log_support::short_reason(&err.to_string())
    ));
}

/// 允许普通文件的符号链接。检查后路径也可能被换成管道，因此以非阻塞方式
/// 打开并复核句柄，避免启动过程等待写端。
pub(super) fn open_config_file(path: &Path) -> io::Result<std::fs::File> {
    if !std::fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    #[cfg(unix)]
    let file = {
        use rustix::fs::{open, Mode, OFlags};
        std::fs::File::from(open(
            path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC,
            Mode::empty(),
        )?)
    };
    #[cfg(not(unix))]
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(file)
}

/// 创建目标时必须独占文件名，避免覆盖检查之后由其他进程写入的配置。
pub(super) fn migrate_config_file(source: &Path, target: &Path) -> std::io::Result<()> {
    let dir = target.parent().expect("configuration directory");
    std::fs::create_dir_all(dir)?;
    match std::fs::hard_link(source, target) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let mut staged = tempfile::NamedTempFile::new_in(dir)?;
            std::io::copy(&mut open_config_file(source)?, &mut staged)?;
            staged.persist_noclobber(target).map_err(|err| err.error)?;
        }
        Err(e) => return Err(e),
    }
    std::fs::remove_file(source)
}

pub(crate) fn migrate_config_dir(source_dir: &Path, dir: &Path) {
    if !config_missing(&dir.join(CONFIG_FILE)) || !config_missing(&dir.join(LEGACY_CONFIG_FILE)) {
        return;
    }
    let source = external_config_path(source_dir);
    if source.is_file() {
        if let Err(e) = migrate_config_file(&source, &dir.join(CONFIG_FILE)) {
            warn_user_config_io("migrate", &source, &e);
        }
    }
}

/// ReplaceFileW can briefly move the original out of the way. Readers and
/// creators must enter the same critical section before checking for existence.
#[cfg(windows)]
pub(super) struct StartupGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for StartupGuard {
    fn drop(&mut self) {
        // SAFETY: the creating thread owns this handle and the mutex.
        unsafe {
            windows_sys::Win32::System::Threading::ReleaseMutex(self.0);
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
pub(super) fn startup_guard() -> io::Result<StartupGuard> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, WaitForSingleObject},
    };
    // SAFETY: static NUL-terminated name, no security attributes or borrowed handles.
    unsafe {
        let handle = CreateMutexW(
            std::ptr::null(),
            0,
            windows_sys::w!("Local\\YeZi.Config.Startup"),
        );
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        match WaitForSingleObject(handle, 15000) {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(StartupGuard(handle)),
            _ => {
                CloseHandle(handle);
                Err(io::ErrorKind::TimedOut.into())
            }
        }
    }
}

/// 应用启动时准备用户的 `yezi.toml`：缺失时创建，已有文件换用新的段头写法并补入缺少的字段。
pub fn prepare_user_config_file(config_dir: &Path) {
    #[cfg(windows)]
    let _guard = match startup_guard() {
        Ok(lock) => lock,
        Err(err) => {
            warn_user_config_io("startup lock", config_dir, &err);
            return;
        }
    };
    #[cfg(unix)]
    let _guard = match (|| -> io::Result<_> {
        std::fs::create_dir_all(config_dir)?;
        let dir = std::fs::File::open(config_dir)?;
        dir.lock()?;
        Ok(dir)
    })() {
        Ok(dir) => dir,
        Err(err) => {
            warn_user_config_io("startup lock", config_dir, &err);
            return;
        }
    };
    if !recovery::sweep(config_dir) && config_missing(&config_dir.join(CONFIG_FILE)) {
        // Do not mask a potentially recoverable user file with a default template.
        return;
    }
    ensure_user_config_file_in(config_dir);
    update_user_config_file_in(config_dir);
}

/// 优先保留现有配置，原样迁移旧文件，仅在两者都缺失时创建模板。
pub(super) fn ensure_user_config_file_in(config_dir: &Path) -> bool {
    let target = config_dir.join(CONFIG_FILE);
    if !config_missing(&target) {
        return false;
    }
    let legacy = config_dir.join(LEGACY_CONFIG_FILE);
    if !config_missing(&legacy) {
        if !legacy.is_file() {
            return false;
        }
        return match migrate_config_file(&legacy, &target) {
            Ok(()) => true,
            Err(err) => {
                // 不生成会遮蔽旧配置的模板，加载时仍可读取旧文件。
                warn_user_config_io("migrate", &legacy, &err);
                false
            }
        };
    }
    if let Err(err) = std::fs::create_dir_all(config_dir) {
        warn_user_config_io("dir create", config_dir, &err);
        return false;
    }
    let locked = ProjectConfig::default().compile_locks.locked;
    let template = render_user_config_template(EMBEDDED_CONFIG, &locked);
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
    {
        Ok(mut file) => {
            if let Err(err) = file.write_all(template.as_bytes()) {
                drop(file);
                let _ = std::fs::remove_file(&target);
                warn_user_config_io("write", &target, &err);
                return false;
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => false,
        Err(err) => {
            warn_user_config_io("create", &target, &err);
            false
        }
    }
}

/// 失败只记启动告警：缺少的字段本来就使用默认值，下次启动会重试。
fn update_user_config_file_in(config_dir: &Path) {
    let path = config_dir.join(CONFIG_FILE);
    // 读不出或格式有误的文件保持原样，由加载流程告警。
    let Ok(original) = ConfigSnapshot::read(&path) else {
        return;
    };
    let locked = ProjectConfig::default().compile_locks.locked;
    let updated = activate_section_headers(&original.content, EMBEDDED_CONFIG, &locked);
    let updated = add_missing_fields(&updated, EMBEDDED_CONFIG, &locked).unwrap_or(updated);
    if updated == original.content {
        return;
    }
    if let Err(err) = original.replace_if_unchanged(&path, updated.as_bytes()) {
        warn_user_config_io("update", &path, &err);
    }
}

struct ConfigSnapshot {
    target: PathBuf,
    identity: FileIdentity,
    content: String,
}

/// Windows 发布前须关闭原件和替换件的句柄，保留两个文件的身份以核验换出物。
#[derive(PartialEq, Eq)]
struct FileIdentity {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    metadata: unix_metadata::Metadata,
    #[cfg(windows)]
    attributes: u32,
    volume: u64,
    index: u64,
    links: u64,
}

impl FileIdentity {
    #[cfg(windows)]
    fn read(file: &std::fs::File) -> io::Result<Self> {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_NORMAL,
        };
        let info = winapi_util::file::information(file)?;
        Ok(Self {
            // ReplaceFileW can mark the backup for archiving. NORMAL represents
            // the absence of other attributes and can disappear with that bit.
            attributes: file.metadata()?.file_attributes()
                & !(FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_NORMAL),
            volume: info.volume_serial_number(),
            index: info.file_index(),
            links: info.number_of_links(),
        })
    }

    #[cfg(unix)]
    fn read(file: &std::fs::File) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let info = file.metadata()?;
        Ok(Self {
            #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
            metadata: unix_metadata::Metadata::read(file)?,
            volume: info.dev(),
            index: info.ino(),
            links: info.nlink(),
        })
    }

    #[cfg(not(any(unix, windows)))]
    fn read(_: &std::fs::File) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn matches(&self, path: &Path, content: &[u8]) -> io::Result<bool> {
        if !std::fs::symlink_metadata(path)?.is_file() {
            return Ok(false);
        }
        let mut file = open_config_file(path)?;
        if Self::read(&file)? != *self {
            return Ok(false);
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes == content)
    }
}

#[cfg(test)]
thread_local! {
    static BEFORE_CONFIG_PUBLISH: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
    static AFTER_CONFIG_PUBLISH: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

/// 新文件从创建时就使用原件的访问控制，防止写完内容到发布之间继承更宽的目录权限。
#[cfg(windows)]
fn stage_config(dir: &Path, source: &std::fs::File) -> io::Result<tempfile::NamedTempFile> {
    use std::os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    };
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE},
        Security::{
            GetKernelObjectSecurity, SetSecurityDescriptorControl, DACL_SECURITY_INFORMATION,
            SECURITY_ATTRIBUTES, SE_DACL_PROTECTED,
        },
        Storage::FileSystem::{CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL},
    };
    let mut len = 0;
    let handle = source.as_raw_handle();
    // SAFETY: 原件保持打开，第一次查询长度，第二次传入足够大且对齐的自相对描述符缓冲区。
    let mut descriptor = unsafe {
        GetKernelObjectSecurity(
            handle,
            DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            0,
            &mut len,
        );
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut data = vec![0u64; (len as usize).div_ceil(8)];
        let ptr = data.as_mut_ptr().cast();
        if GetKernelObjectSecurity(handle, DACL_SECURITY_INFORMATION, ptr, len, &mut len) == 0
            || SetSecurityDescriptorControl(ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED) == 0
        {
            return Err(io::Error::last_os_error());
        }
        data
    };
    tempfile::Builder::new().make_in(dir, |path| {
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let security = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.as_mut_ptr().cast(),
            bInheritHandle: 0,
        };
        // SAFETY: 路径与描述符在同步调用期间有效，成功时仅将新句柄移交一次。
        unsafe {
            let file = CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                &security,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            );
            if file == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(std::fs::File::from_raw_handle(file))
        }
    })
}

impl ConfigSnapshot {
    fn read(path: &Path) -> io::Result<Self> {
        let target = std::fs::canonicalize(path)?;
        let mut file = open_config_file(&target)?;
        let identity = FileIdentity::read(&file)?;
        let mut content = String::new();
        file.read_to_string(&mut content)?;
        Ok(Self {
            target,
            identity,
            content,
        })
    }

    /// 只替换最初读到的文件。编辑器保存或同步工具切换链接后，留待下次启动再补全。
    fn replace_if_unchanged(self, path: &Path, content: &[u8]) -> io::Result<()> {
        // 原子替换只改一个目录项，会让其他硬链接继续指向旧配置。
        // 交换后还要通过 FileIdentity 核对临近发布时才增加的链接。
        if self.identity.links != 1 {
            return Ok(());
        }
        let permissions = std::fs::metadata(&self.target)?.permissions();
        if permissions.readonly() {
            return Ok(());
        }
        let dir = self.target.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let stage = builder.prefix(".yezi-config-").tempdir_in(dir)?;
        let mut current = open_config_file(&self.target)?;
        current.try_lock().map_err(io::Error::from)?;
        let mut saved = String::new();
        current.read_to_string(&mut saved)?;
        if saved != self.content
            || current.metadata()?.permissions() != permissions
            || std::fs::canonicalize(path)? != self.target
            || FileIdentity::read(&current)? != self.identity
        {
            return Ok(());
        }
        #[cfg(windows)]
        let mut staged = stage_config(stage.path(), &current)?;
        #[cfg(not(windows))]
        let mut staged = tempfile::NamedTempFile::new_in(stage.path())?;
        staged.write_all(content)?;
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        self.identity.metadata.copy_to(&current, staged.as_file())?;
        #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
        staged.as_file().set_permissions(permissions.clone())?;
        staged.as_file().sync_all()?;
        drop(current);
        let staged_id = FileIdentity::read(staged.as_file())?;
        let replacement = stage.path().join("candidate");
        staged
            .into_temp_path()
            .persist(&replacement)
            .map_err(|e| e.error)?;
        recovery::record(stage.path(), &self, &staged_id, content)?;
        // 交换后目录中可能只有一份编辑器刚刚保存的文件。任何错误都不能让
        // TempDir 的析构或下一次启动清理掉它。
        let recovery = stage.keep();
        #[cfg(test)]
        if let Some(save) = BEFORE_CONFIG_PUBLISH.take() {
            save(&self.target);
        }
        let result = self.publish(
            path,
            &replacement,
            &recovery,
            content,
            &staged_id,
            permissions,
        );
        std::fs::remove_file(recovery.join(recovery::MARKER))?;
        match result {
            Ok(()) => std::fs::remove_dir(recovery),
            Err(err) => {
                // 交换被拒时只清理自己写的文件，绝不递归删除恢复目录。
                if staged_id.matches(&replacement, content).unwrap_or(false) {
                    let _ = std::fs::remove_file(replacement);
                }
                if std::fs::remove_dir(&recovery).is_ok() {
                    return Err(err);
                }
                Err(io::Error::new(
                    err.kind(),
                    format!("{err} ({})", recovery.display()),
                ))
            }
        }
    }

    fn publish(
        self,
        path: &Path,
        replacement: &Path,
        recovery: &Path,
        content: &[u8],
        staged_id: &FileIdentity,
        permissions: std::fs::Permissions,
    ) -> io::Result<()> {
        let previous = exchange_config(&self.target, replacement, &recovery.join("previous"))?;
        #[cfg(test)]
        if let Some(save) = AFTER_CONFIG_PUBLISH.take() {
            save(&self.target);
        }
        // 文件锁无法阻止编辑器通过重命名切换目录项，必须核对实际换出的文件。
        let unchanged = std::fs::canonicalize(path).ok().as_ref() == Some(&self.target)
            && std::fs::symlink_metadata(&previous).is_ok_and(|m| {
                // Windows sets the archive bit on the backup during replacement.
                #[cfg(windows)]
                let same = m.permissions().readonly() == permissions.readonly();
                #[cfg(not(windows))]
                let same = m.permissions() == permissions;
                m.is_file() && same
            })
            && self
                .identity
                .matches(&previous, self.content.as_bytes())
                .unwrap_or(false);
        if unchanged {
            return std::fs::remove_file(previous);
        }
        // 还原同样必须保留被换出的文件。连续保存时保留两份内容并告警。
        if !staged_id.matches(&self.target, content)? {
            return Err(io::Error::other(
                "configuration changed again, previous save retained",
            ));
        }
        let displaced = exchange_config(&self.target, &previous, &recovery.join("displaced"))?;
        if !staged_id.matches(&displaced, content)? {
            return Err(io::Error::other(
                "configuration changed during recovery, both saves retained",
            ));
        }
        std::fs::remove_file(displaced)
    }
}

/// 成功时返回原目录项的当前位置。无法原子保留旧文件时放弃自动补全。
#[cfg(windows)]
fn exchange_config(target: &Path, replacement: &Path, backup: &Path) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let (to, from, old) = (wide(target), wide(replacement), wide(backup));
    // SAFETY: 三个以 NUL 结尾的 UTF-16 缓冲区均存活至同步调用结束。
    let ok = unsafe {
        ReplaceFileW(
            to.as_ptr(),
            from.as_ptr(),
            old.as_ptr(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if ok == 0 {
        let err = io::Error::last_os_error();
        // Windows 在移动新文件失败时，可能已经移走原件。只在原路径空缺时补回。
        if backup.is_file() {
            let _ = std::fs::hard_link(backup, target);
        }
        return Err(err);
    }
    Ok(backup.to_owned())
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn exchange_config(target: &Path, replacement: &Path, _backup: &Path) -> io::Result<PathBuf> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, replacement, CWD, target, RenameFlags::EXCHANGE)?;
    Ok(replacement.to_owned())
}

#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple"
)))]
fn exchange_config(_: &Path, _: &Path, _: &Path) -> io::Result<PathBuf> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn commented_ranges_and_bom_are_stable() {
        let template = "[settings]\nx = 2\ny = 3\n";
        let user = "[settings]\n# x = 2 取值 [1, 100)\n# y = 3\n";
        assert!(add_missing_fields(user, template, &[]).is_none());
        let old = format!("\u{feff}{LEGACY_USER_CONFIG_HEADER}");
        assert_eq!(
            activate_section_headers(&old, template, &[]),
            format!("\u{feff}{USER_CONFIG_HEADER}")
        );
    }

    #[cfg(windows)]
    #[test]
    fn first_preparation_updates_files_without_the_archive_attribute() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG_FILE);
        fs::write(&file, "[limits]\ninstaller_min_size_kb = 128\n").unwrap();
        let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: name is NUL-terminated and remains live for the call.
        assert_ne!(
            unsafe { SetFileAttributesW(name.as_ptr(), FILE_ATTRIBUTE_NORMAL) },
            0
        );
        prepare_user_config_file(dir.path());
        let content = fs::read_to_string(file).unwrap();
        assert!(content.contains("installer_min_size_kb = 128"));
        assert!(content.contains("# recent_view_display_limit = "));
    }

    #[test]
    fn concurrent_preparation_keeps_the_user_value() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CONFIG_FILE);
        fs::write(&file, "[limits]\ninstaller_min_size_kb = 128\n").unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| prepare_user_config_file(dir.path()));
            }
        });
        let content = fs::read_to_string(file).unwrap();
        assert!(content.contains("installer_min_size_kb = 128"));
        assert_eq!(content.matches("# recent_view_display_limit = ").count(), 1);
    }

    #[test]
    fn config_snapshot_rejects_non_files_before_opening_them() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(CONFIG_FILE);
        fs::create_dir(&path).unwrap();
        assert!(
            matches!(ConfigSnapshot::read(&path), Err(e) if e.kind() == io::ErrorKind::InvalidInput)
        );
        prepare_user_config_file(tmp.path());
        assert!(path.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn startup_skips_unconnected_fifos_including_symlink_targets() {
        use std::os::unix::fs::{symlink, FileTypeExt};
        for linked in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join(CONFIG_FILE);
            let fifo = if linked {
                tmp.path().join("pipe")
            } else {
                path.clone()
            };
            assert!(std::process::Command::new("mkfifo")
                .arg(&fifo)
                .status()
                .unwrap()
                .success());
            if linked {
                symlink(&fifo, &path).unwrap();
            }
            let (send, receive) = std::sync::mpsc::channel();
            let dir = tmp.path().to_owned();
            std::thread::spawn(move || {
                prepare_user_config_file(&dir);
                send.send(()).unwrap();
            });
            receive
                .recv_timeout(std::time::Duration::from_secs(3))
                .expect("startup waited for a FIFO writer");
            assert!(fs::metadata(&path).unwrap().file_type().is_fifo());
            assert_eq!(path.is_symlink(), linked);
        }
    }

    #[test]
    fn startup_preserves_shared_config_hard_links_even_at_publication() {
        for late in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(CONFIG_FILE);
            let master = dir.path().join("master.toml");
            fs::write(&path, "value = 1").unwrap();
            if late {
                BEFORE_CONFIG_PUBLISH.set(Some(|p| {
                    fs::hard_link(p, p.with_file_name("master.toml")).unwrap()
                }));
            } else {
                fs::hard_link(&path, &master).unwrap();
            }
            prepare_user_config_file(dir.path());
            assert!(BEFORE_CONFIG_PUBLISH.take().is_none());
            fs::write(master, "value = 2").unwrap();
            assert_eq!(
                fs::read_to_string(path).unwrap(),
                "value = 2",
                "late={late}"
            );
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        }
    }

    #[cfg(windows)]
    #[test]
    fn startup_keeps_the_protected_file_dacl() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Security::{
            GetFileSecurityW, GetSecurityDescriptorControl, SetFileSecurityW,
            SetSecurityDescriptorControl, DACL_SECURITY_INFORMATION,
            PROTECTED_DACL_SECURITY_INFORMATION, SE_DACL_PROTECTED,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        fn security(path: &Path) -> Vec<u64> {
            let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
            let mut len = 0;
            // SAFETY: Query the size first, then allocate an aligned buffer for the descriptor.
            unsafe {
                GetFileSecurityW(
                    wide.as_ptr(),
                    DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    0,
                    &mut len,
                );
                assert!(len > 0);
                let mut data = vec![0u64; (len as usize).div_ceil(8)];
                assert_ne!(
                    GetFileSecurityW(
                        wide.as_ptr(),
                        DACL_SECURITY_INFORMATION,
                        data.as_mut_ptr().cast(),
                        len,
                        &mut len
                    ),
                    0
                );
                data
            }
        }
        let mut initial = security(&path);
        // SAFETY: The descriptor and the NUL-terminated path remain valid for the call.
        unsafe {
            assert_ne!(
                SetSecurityDescriptorControl(
                    initial.as_mut_ptr().cast(),
                    SE_DACL_PROTECTED,
                    SE_DACL_PROTECTED
                ),
                0
            );
            assert_ne!(
                SetFileSecurityW(
                    wide.as_ptr(),
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    initial.as_mut_ptr().cast()
                ),
                0
            );
        }
        fn protected(path: &Path) -> bool {
            let mut control = 0;
            let mut revision = 0;
            let mut sd = security(path);
            // SAFETY: Read the freshly retrieved descriptor into two initialized outputs.
            unsafe {
                assert_ne!(
                    GetSecurityDescriptorControl(
                        sd.as_mut_ptr().cast(),
                        &mut control,
                        &mut revision
                    ),
                    0
                );
            }
            control & SE_DACL_PROTECTED != 0
        }
        let inherited = dir.path().join("ordinary.toml");
        fs::write(&inherited, "value = 3").unwrap();
        let before = protected(&inherited);
        ConfigSnapshot::read(&inherited)
            .unwrap()
            .replace_if_unchanged(&inherited, b"value = 3\n# field")
            .unwrap();
        assert_eq!(
            protected(&inherited),
            before,
            "preserve inheritance on an ordinary config"
        );
        assert!(protected(&path));
        BEFORE_CONFIG_PUBLISH.set(Some(|path| {
            let stage = fs::read_dir(path.parent().unwrap())
                .unwrap()
                .flatten()
                .find(|e| e.file_name().to_string_lossy().starts_with(".yezi-config-"))
                .unwrap()
                .path();
            let staged = stage.join("candidate");
            assert!(
                protected(&staged),
                "temporary configuration must not inherit broader permissions"
            );
        }));
        prepare_user_config_file(dir.path());
        assert!(BEFORE_CONFIG_PUBLISH.take().is_none());
        assert!(protected(&path));
        assert!(fs::read_to_string(path)
            .unwrap()
            .contains("recent_view_display_limit"));
    }

    #[test]
    fn startup_preserves_editor_saves_after_the_last_snapshot_check() {
        let overwrite: fn(&Path) = |path| fs::write(path, "value = 9").unwrap();
        let replace: fn(&Path) = |path| {
            let mut edit = tempfile::NamedTempFile::new_in(path.parent().unwrap()).unwrap();
            edit.write_all(b"value = 9").unwrap();
            edit.persist(path).unwrap();
        };
        for save in [overwrite, replace] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(CONFIG_FILE);
            fs::write(&path, "value = 1").unwrap();
            BEFORE_CONFIG_PUBLISH.set(Some(save));
            prepare_user_config_file(dir.path());
            assert!(BEFORE_CONFIG_PUBLISH.take().is_none());
            assert_eq!(fs::read_to_string(&path).unwrap(), "value = 9");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn a_same_content_editor_replacement_at_publication_keeps_its_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let edit = dir.path().join("edited");
        fs::write(&edit, "value = 1").unwrap();
        let edited_id = FileIdentity::read(&fs::File::open(&edit).unwrap()).unwrap();
        BEFORE_CONFIG_PUBLISH.set(Some(|p| fs::rename(p.with_file_name("edited"), p).unwrap()));
        prepare_user_config_file(dir.path());
        assert!(edited_id.matches(&path, b"value = 1").unwrap());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn startup_cleans_only_verified_interrupted_exchanges() {
        for published in [false, true] {
            for edited in [false, true] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join(CONFIG_FILE);
                fs::write(&path, "value = 1").unwrap();
                let original = ConfigSnapshot::read(&path).unwrap();
                let interrupt: fn(&Path) = |_| panic!("interrupted");
                if published {
                    AFTER_CONFIG_PUBLISH.set(Some(interrupt));
                } else {
                    BEFORE_CONFIG_PUBLISH.set(Some(interrupt));
                }
                assert!(std::panic::catch_unwind(|| {
                    original
                        .replace_if_unchanged(&path, b"value = 1\n# field")
                        .unwrap()
                })
                .is_err());
                let stage = fs::read_dir(dir.path())
                    .unwrap()
                    .flatten()
                    .map(|e| e.path())
                    .find(|p| p.is_dir())
                    .unwrap();
                let saved = fs::read_dir(&stage)
                    .unwrap()
                    .flatten()
                    .find(|e| e.file_name() != recovery::MARKER)
                    .unwrap()
                    .path();
                if edited {
                    fs::write(&saved, "value = 5").unwrap();
                }
                let empty = dir.path().join(".yezi-config-empty");
                fs::create_dir(&empty).unwrap();
                assert_eq!(recovery::sweep(dir.path()), !edited);
                assert!(!empty.exists());
                assert_eq!(stage.exists(), edited);
                if edited {
                    assert_eq!(fs::read_to_string(saved).unwrap(), "value = 5");
                }
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    if published {
                        "value = 1\n# field"
                    } else {
                        "value = 1"
                    }
                );
            }
        }
    }

    #[test]
    fn missing_config_with_unverified_backup_is_not_masked_by_a_template() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join(".yezi-config-old");
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join("previous"), "value = 7").unwrap();
        prepare_user_config_file(dir.path());
        assert!(!dir.path().join(CONFIG_FILE).exists());
        assert_eq!(
            fs::read_to_string(stage.join("previous")).unwrap(),
            "value = 7"
        );
    }

    #[test]
    fn consecutive_saves_keep_the_latest_live_and_the_first_recoverable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let original = ConfigSnapshot::read(&path).unwrap();
        BEFORE_CONFIG_PUBLISH.set(Some(|p| fs::write(p, "value = 2").unwrap()));
        AFTER_CONFIG_PUBLISH.set(Some(|p| fs::write(p, "value = 3").unwrap()));
        let err = original
            .replace_if_unchanged(&path, b"value = 1\n# extra")
            .unwrap_err();
        assert_eq!(fs::read_to_string(&path).unwrap(), "value = 3");
        let recovery = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.is_dir())
            .unwrap();
        assert!(err
            .to_string()
            .contains(recovery.file_name().unwrap().to_str().unwrap()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&recovery).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        assert!(!recovery::sweep(dir.path()));
        let saved = fs::read_dir(recovery)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read_to_string(saved).unwrap(), "value = 2");
    }

    #[test]
    fn deleting_the_config_at_publication_does_not_recreate_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let original = ConfigSnapshot::read(&path).unwrap();
        BEFORE_CONFIG_PUBLISH.set(Some(|p| fs::remove_file(p).unwrap()));
        assert!(original.replace_if_unchanged(&path, b"# extra").is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn config_update_does_not_overwrite_an_intervening_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let original = ConfigSnapshot::read(&path).unwrap();
        fs::write(&path, "value = 2").unwrap();
        original
            .replace_if_unchanged(&path, b"value = 1\n# extra")
            .unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "value = 2");
    }

    #[test]
    fn same_bytes_in_a_replaced_config_are_not_the_original_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        fs::write(&path, "value = 1").unwrap();
        let original = ConfigSnapshot::read(&path).unwrap();
        fs::rename(&path, dir.path().join("saved")).unwrap();
        fs::write(&path, "value = 1").unwrap();
        original.replace_if_unchanged(&path, b"# extra").unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "value = 1");
    }

    #[test]
    fn changing_a_config_link_keeps_both_targets_untouched() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as symlink;
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join(CONFIG_FILE);
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        fs::write(&first, "value = 1").unwrap();
        fs::write(&second, "value = 2").unwrap();
        if let Err(e) = symlink(&first, &link) {
            if cfg!(windows) && e.raw_os_error() == Some(1314) {
                return;
            }
            panic!("{e}");
        }
        let original = ConfigSnapshot::read(&link).unwrap();
        fs::remove_file(&link).unwrap();
        symlink(&second, &link).unwrap();
        original.replace_if_unchanged(&link, b"# extra").unwrap();
        assert_eq!(fs::read_to_string(first).unwrap(), "value = 1");
        assert_eq!(fs::read_to_string(link).unwrap(), "value = 2");
    }
}
