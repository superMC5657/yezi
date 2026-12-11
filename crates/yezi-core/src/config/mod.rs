//! 运行时统一配置中心：加载编译期嵌入的 `config.toml`，并在启动时按 `[compile_locks]`
//! 与防呆校验策略合并外部 `config.toml` 覆写。

mod license_gate;
mod override_guard;
mod schema;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;

pub(super) const EMBEDDED_CONFIG: &str = include_str!("../../../../config.toml");

pub(crate) use license_gate::normalize_license_token;
pub use license_gate::DEFAULT_LICENSE_ALLOWLIST;
pub(crate) use schema::embedded_catalog_json;
pub use schema::{
    AppConfig, CacheConfig, CatalogConfig, CompileLocksConfig, IconFetchConfig, LaunchpadConfig,
    LicenseGateConfig, LimitsConfig, LoggingConfig, NetworkConfig, OauthConfig, ProjectConfig,
    RuntimeConfig, SiteConfig, TrendsConfig, UpdaterConfig, ONLINE_SEARCH_PER_PAGE_MAX,
    ONLINE_SEARCH_PER_PAGE_MIN,
};

static GLOBAL_CONFIG: OnceLock<ProjectConfig> = OnceLock::new();
static CONFIG_SOURCE: OnceLock<String> = OnceLock::new();
static STARTUP_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub(super) fn push_startup_warning(msg: String) {
    if let Ok(mut w) = STARTUP_WARNINGS.lock() {
        w.push(msg);
    }
}

pub fn config_source_summary() -> &'static str {
    let _ = get_project_config();
    CONFIG_SOURCE
        .get()
        .map(String::as_str)
        .unwrap_or("embedded")
}

pub fn take_startup_warnings() -> Vec<String> {
    STARTUP_WARNINGS
        .lock()
        .map(|mut w| std::mem::take(&mut *w))
        .unwrap_or_default()
}

/// 外部 config.toml 候选（全绝对路径，消除 CWD 依赖——同一机器不同工作目录
/// 读到同一份配置）：安装目录随包覆盖优先，其次用户配置目录（与数据目录同域）。
/// 开发期覆写走嵌入文件（`include_str!` 随构建生效）或放置于 target 调试目录。
/// 用户配置目录按编译期 `[app]` 通道与标识解析（`stable` 不带 `.preview` 后缀）。
fn external_config_candidates_for(app: &AppConfig) -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
    {
        candidates.push(dir.join("config.toml"));
    }
    candidates.push(crate::runtime::resolve_platform_app_data_dir(app).join("config.toml"));
    candidates
}

#[cfg(test)]
fn external_config_candidates() -> Vec<std::path::PathBuf> {
    external_config_candidates_for(&ProjectConfig::default().app)
}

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

/// 从编译期嵌入的 `config.toml` 生成用户配置目录覆写模板：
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
        if section_locked {
            let delta = bracket_delta(trimmed);
            if delta > 0 {
                skipping_multiline_value = true;
                bracket_depth = delta;
            }
            continue;
        }

        let key = trimmed.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
        let key_locked =
            !key.is_empty() && override_guard::is_path_locked(locked, &format!("{sec}.{key}"));
        if key_locked {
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

fn warn_user_config_io(op: &str, path: &std::path::Path, err: &std::io::Error) {
    push_startup_warning(format!(
        "user config.toml {} failed path='{}' reason={}",
        op,
        path.display(),
        crate::log_support::short_reason(&err.to_string())
    ));
}

/// 在指定配置目录不存在 `config.toml` 时独占创建并写入用户覆写配置模板；已存在时原样保留，失败仅记启动告警不阻塞启动。
pub(crate) fn ensure_user_config_file_in(config_dir: &std::path::Path) -> bool {
    use std::io::Write;

    let target = config_dir.join("config.toml");
    if target.exists() {
        return false;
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

/// 应用启动时确保默认配置目录下存在可编辑的 `config.toml`（缺失则生成全注释覆写模板，已存在不覆盖）。
/// 若设置了 `YEZI_DATA_DIR` 覆盖则跳过，避免隔离运行或测试污染宿主默认配置目录。
pub fn ensure_user_config_file() {
    let env_overridden =
        std::env::var_os("YEZI_DATA_DIR").is_some_and(|v| !v.to_string_lossy().trim().is_empty());
    if env_overridden {
        return;
    }
    // `app` 段受 `[compile_locks]` 锁定，此处直接读取嵌入 `[app]` 解析默认配置目录，
    // 避免在生成模板前固化 `GLOBAL_CONFIG`。
    let compiled = ProjectConfig::default();
    let dir = crate::runtime::resolve_platform_app_data_dir(&compiled.app);
    let _ = ensure_user_config_file_in(&dir);
}

pub fn get_project_config() -> &'static ProjectConfig {
    GLOBAL_CONFIG.get_or_init(|| {
        let compiled = ProjectConfig::default();
        // 单测环境隔离宿主机用户目录下的外部 config.toml，避免本机自定义项污染断言；
        // 外部覆写逻辑由 config::tests 针对临时目录与 load_external_config 独立验证。
        if cfg!(test) {
            let _ = CONFIG_SOURCE.set("embedded".to_string());
            return compiled;
        }
        let candidates = external_config_candidates_for(&compiled.app);
        for path in &candidates {
            if !path.is_file() {
                continue;
            }
            let parsed = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|content| {
                    override_guard::load_external_config(&content, path.parent(), &compiled)
                });
            match parsed {
                Ok((effective, warnings)) => {
                    let _ = CONFIG_SOURCE.set(format!("external({})", path.display()));
                    for w in warnings {
                        push_startup_warning(w);
                    }
                    return effective;
                }
                Err(reason) => {
                    push_startup_warning(format!(
                        "external config.toml parse failed path='{}' reason={}",
                        path.display(),
                        crate::log_support::short_reason(&reason)
                    ));
                }
            }
        }
        let _ = CONFIG_SOURCE.set("embedded".to_string());
        compiled
    })
}

/// 运行错误策略当前值（config.toml 缺失时按构建类型回退）。
pub fn is_strict_errors() -> bool {
    get_project_config().runtime.strict_errors
}

/// 有效超时：取统一配置中枢 `network.api_timeout_seconds`，0 视为未设置用 `fallback`。
pub(crate) fn api_timeout_or(fallback: std::time::Duration) -> std::time::Duration {
    let secs = get_project_config().network.api_timeout_seconds;
    if secs > 0 {
        std::time::Duration::from_secs(secs)
    } else {
        fallback
    }
}

#[cfg(test)]
mod channel_candidate_tests {
    use super::*;

    #[test]
    fn external_config_candidates_follow_compiled_app_channel() {
        let stable = AppConfig {
            identifier: "com.yezi.app".to_string(),
            channel: "stable".to_string(),
        };
        let user_cfg = external_config_candidates_for(&stable)
            .pop()
            .expect("user config candidate");
        let parent = user_cfg.parent().unwrap().to_string_lossy().into_owned();
        assert!(
            parent.ends_with("com.yezi.app"),
            "stable channel must not look up .preview config dir, got {parent}"
        );
    }
}
