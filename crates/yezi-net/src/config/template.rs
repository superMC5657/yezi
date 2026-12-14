//! 用户配置目录 `yezi.toml` 全注释覆写模板渲染与启动期独占生成。

use super::{
    config_missing, external_config_path, override_guard, push_startup_warning, ProjectConfig,
    CONFIG_FILE, EMBEDDED_CONFIG, LEGACY_CONFIG_FILE,
};
use std::path::Path;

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

/// 从编译期嵌入的 `config/yezi.toml` 生成用户配置目录覆写模板：
/// - 剔除 `[compile_locks]` 与已编译期锁定的段/字段；
/// - 将所有可覆写段头与键值注释化，避免默认落盘冻结未来基线或触发锁定告警；
/// - 用户按需取消 `# ` 注释即可覆写对应项。
pub(super) fn render_user_config_template(embedded: &str, locked: &[String]) -> String {
    let mut out = String::from(
        "# YeZi 用户覆写配置 (User Override Configuration)\n\
         # 取消对应配置段与字段前的 `# ` 注释并重启即可覆写默认值；\n\
         # 保持注释状态的配置项始终沿用应用内置基线（随版本更新自动生效）。\n",
    );

    let mut current_section: Option<String> = None;
    let mut section_locked = false;
    let mut section_header_emitted = false;
    let mut pending_comments: Vec<&str> = Vec::new();
    let mut skipping_multiline_value = false;
    let mut bracket_depth: i32 = 0;

    for raw_line in embedded.lines() {
        let trimmed = raw_line.trim();

        if skipping_multiline_value {
            bracket_depth += bracket_delta(trimmed);
            if bracket_depth <= 0 {
                skipping_multiline_value = false;
                bracket_depth = 0;
            }
            continue;
        }

        if trimmed.is_empty() {
            pending_comments.clear();
            continue;
        }

        if trimmed.starts_with('#') {
            if current_section.is_some() && !section_locked {
                pending_comments.push(trimmed);
            }
            continue;
        }

        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let sec = trimmed[1..trimmed.len() - 1].trim();
            current_section = Some(sec.to_string());
            section_locked = sec == "compile_locks" || override_guard::is_path_locked(locked, sec);
            section_header_emitted = false;
            pending_comments.clear();
            continue;
        }

        let Some(sec) = current_section.as_deref() else {
            continue;
        };
        let key = trimmed.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
        let line_locked = section_locked
            || (!key.is_empty() && override_guard::is_path_locked(locked, &format!("{sec}.{key}")));
        if line_locked {
            pending_comments.clear();
            let delta = bracket_delta(trimmed);
            if delta > 0 {
                skipping_multiline_value = true;
                bracket_depth = delta;
            }
            continue;
        }

        if !section_header_emitted {
            out.push('\n');
            out.push_str("# [");
            out.push_str(sec);
            out.push_str("]\n");
            section_header_emitted = true;
        }
        for c in pending_comments.drain(..) {
            out.push_str(c);
            out.push('\n');
        }
        out.push_str("# ");
        out.push_str(trimmed);
        out.push('\n');
    }

    out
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

/// 优先保留现有配置，原样迁移旧文件，仅在两者都缺失时创建全注释模板。
pub fn ensure_user_config_file_in(config_dir: &std::path::Path) -> bool {
    use std::io::Write;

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
    let compiled = ProjectConfig::default();
    let template = render_user_config_template(EMBEDDED_CONFIG, &compiled.compile_locks.locked);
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

/// 应用启动时确保默认配置目录下存在可编辑的 `yezi.toml`（缺失则生成全注释覆写模板，已存在不覆盖）。
/// 若设置了 `YEZI_DATA_DIR` 覆盖则跳过，避免隔离运行或测试污染宿主默认配置目录。
pub fn ensure_user_config_file() {
    if crate::app_dirs::has_custom_data_dir_env() {
        return;
    }
    let app = super::active_process_app_config();
    let dir = crate::resolve_platform_app_data_dir(&app);
    let _ = ensure_user_config_file_in(&dir);
}
