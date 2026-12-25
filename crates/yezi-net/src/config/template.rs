//! 用户配置目录的 `yezi.toml`：缺失时创建，已有文件只补入缺少的字段。
//! 段头直接生效，字段写成注释：启用一项只需去掉一处注释符，没启用的项继续跟随默认值。

use super::{
    config_missing, external_config_path, override_guard, push_startup_warning, ProjectConfig,
    CONFIG_FILE, EMBEDDED_CONFIG, LEGACY_CONFIG_FILE,
};
use same_file::Handle;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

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
        } else if commented_depth > 0 {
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
            commented_depth = bracket_delta(text);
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
        if let Some(rest) = updated.strip_prefix(&legacy).filter(|_| all_active) {
            return USER_CONFIG_HEADER.replace('\n', eol) + rest;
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

/// 创建目标时必须独占文件名，避免覆盖检查之后由其他进程写入的配置。
pub(super) fn migrate_config_file(source: &Path, target: &Path) -> std::io::Result<()> {
    let dir = target.parent().expect("configuration directory");
    std::fs::create_dir_all(dir)?;
    match std::fs::hard_link(source, target) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let mut staged = tempfile::NamedTempFile::new_in(dir)?;
            std::io::copy(&mut std::fs::File::open(source)?, &mut staged)?;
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

/// 应用启动时准备用户的 `yezi.toml`：缺失时创建，已有文件换用新的段头写法并补入缺少的字段。
pub fn prepare_user_config_file(config_dir: &Path) {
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
    file: Handle,
    content: String,
}

impl ConfigSnapshot {
    fn read(path: &Path) -> io::Result<Self> {
        let target = std::fs::canonicalize(path)?;
        let mut file = Handle::from_file(std::fs::File::open(&target)?)?;
        let mut content = String::new();
        file.as_file_mut().read_to_string(&mut content)?;
        Ok(Self {
            target,
            file,
            content,
        })
    }

    /// 只替换最初读到的文件。编辑器保存或同步工具切换链接后，留待下次启动再补全。
    fn replace_if_unchanged(self, path: &Path, content: &[u8]) -> io::Result<()> {
        let permissions = self.file.as_file().metadata()?.permissions();
        if permissions.readonly() {
            return Ok(());
        }
        let dir = self.target.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        staged.write_all(content)?;
        staged.as_file().set_permissions(permissions.clone())?;
        staged.as_file().sync_all()?;

        let mut current = std::fs::File::open(&self.target)?;
        current.try_lock().map_err(io::Error::from)?;
        let mut saved = String::new();
        current.read_to_string(&mut saved)?;
        if saved != self.content
            || current.metadata()?.permissions() != permissions
            || std::fs::canonicalize(path)? != self.target
            || Handle::from_path(&self.target)? != self.file
        {
            return Ok(());
        }
        // Windows 不允许原子替换仍有打开句柄的目标。
        #[cfg(windows)]
        {
            drop(self.file);
            drop(current);
        }
        staged.persist(&self.target).map_err(|err| err.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
