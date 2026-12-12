//! 运行时统一配置中心：加载编译期嵌入的 `config.toml`，并在启动时按 `[compile_locks]`
//! 与防呆校验策略合并外部 `config.toml` 覆写。

mod license_gate;
mod override_guard;
mod schema;
mod template;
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
pub use template::ensure_user_config_file;
pub(crate) use template::ensure_user_config_file_in;
#[cfg(test)]
use template::render_user_config_template;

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

pub fn get_project_config() -> &'static ProjectConfig {
    GLOBAL_CONFIG.get_or_init(|| {
        let compiled = ProjectConfig::default();
        // 测试环境（含 yezi-core 集成测试与 yezi-gpui 测试，经 dev-dependency feature `test-isolated-config` 启用）
        // 隔离宿主机用户目录下的外部 config.toml，避免本机自定义项污染断言；
        // 外部覆写逻辑由 config::tests 针对临时目录与 load_external_config 独立验证。
        if cfg!(any(test, feature = "test-isolated-config")) {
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
                    yezi_assets::set_installer_min_size_bytes(
                        effective.limits.installer_min_size_bytes(),
                    );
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
        yezi_assets::set_installer_min_size_bytes(compiled.limits.installer_min_size_bytes());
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
