//! 运行时统一配置中心：加载编译期嵌入的 `config/yezi.toml`，并在启动时按 `[compile_locks]`
//! 与防呆校验策略合并外部 `yezi.toml` 覆写。

mod layout;
mod license_gate;
mod override_guard;
mod schema;
mod template;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;
use std::time::Duration;

pub(super) const EMBEDDED_CONFIG: &str = include_str!("../../../../config/yezi.toml");
pub(crate) const CONFIG_FILE: &str = "yezi.toml";
pub(crate) const LEGACY_CONFIG_FILE: &str = "config.toml";

/// 悬空符号链接也占据文件名。只有确认缺失时才能回退或创建配置。
fn config_missing(path: &std::path::Path) -> bool {
    match path.symlink_metadata() {
        Ok(_) => false,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            template::warn_user_config_io("inspect", path, &e);
            false
        }
    }
}

/// 安装目录可能只读，用户目录也可能因文件占用而无法迁移。
pub(crate) fn external_config_path(dir: &std::path::Path) -> std::path::PathBuf {
    let target = dir.join(CONFIG_FILE);
    let legacy = dir.join(LEGACY_CONFIG_FILE);
    if config_missing(&target) && !config_missing(&legacy) {
        legacy
    } else {
        target
    }
}

pub use layout::{CardSize, LayoutConfig, ModalSize};
pub use license_gate::{normalize_license_token, DEFAULT_LICENSE_ALLOWLIST};
pub use schema::embedded_catalog_json;
pub use schema::{
    AppConfig, CacheConfig, CatalogConfig, CompileLocksConfig, IconFetchConfig, LaunchpadConfig,
    LicenseGateConfig, LimitsConfig, LoggingConfig, NetworkConfig, OauthConfig, ProjectConfig,
    ReleaseChannel, RuntimeConfig, SiteConfig, TrendsConfig, UpdaterConfig,
    ONLINE_SEARCH_PER_PAGE_MAX, ONLINE_SEARCH_PER_PAGE_MIN, RECENT_VIEW_DISPLAY_MAX,
};
pub(crate) use template::migrate_config_dir;
pub use template::prepare_user_config_file;
#[cfg(test)]
use template::{
    activate_section_headers, add_missing_fields, ensure_user_config_file_in,
    render_user_config_template,
};

static GLOBAL_CONFIG: OnceLock<ProjectConfig> = OnceLock::new();
static CONFIG_SOURCE: OnceLock<String> = OnceLock::new();
static LEGACY_MIRROR_OVERRIDE: OnceLock<String> = OnceLock::new();

/// 仅用于旧库已选 ghproxy 的迁移；新安装及其他用户设置均不读取此值。
pub fn legacy_mirror_for_migration() -> &'static str {
    get_project_config();
    LEGACY_MIRROR_OVERRIDE
        .get()
        .map(String::as_str)
        .unwrap_or(crate::mirror::DEFAULT_GH_PROXY)
}

static PROCESS_CHANNEL: OnceLock<ReleaseChannel> = OnceLock::new();
static STARTUP_WARNINGS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 在首次冻结全局配置前声明当前进程生效通道（[`ReleaseChannel::Stable`] / [`ReleaseChannel::Preview`]），
/// 使外部 `yezi.toml` 查找、默认目录迁移与自更新端点均以壳层注入通道为真源；仅首调生效。
pub fn set_process_channel(channel: ReleaseChannel) -> ReleaseChannel {
    *PROCESS_CHANNEL.get_or_init(|| channel)
}

/// 返回当前进程生效的 [`AppConfig`]（不触发读取外部 `yezi.toml`，避免过早冻结 `GLOBAL_CONFIG`）。
pub fn active_process_app_config() -> AppConfig {
    let base = ProjectConfig::default().app;
    match PROCESS_CHANNEL.get().copied() {
        Some(ch) => base.with_channel(ch),
        None => base,
    }
}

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

/// 外部 yezi.toml 候选（全绝对路径，消除 CWD 依赖——同一机器不同工作目录
/// 读到同一份配置）：安装目录随包覆盖优先，其次用户配置目录（与数据目录同域）。
/// 开发期覆写走嵌入文件（`include_str!` 随构建生效）或放置于 target 调试目录。
/// 用户配置目录按传入 `app` 的有效通道与标识解析（`stable` 不带 `.preview` 后缀）。
fn external_config_candidates_for(app: &AppConfig) -> Vec<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.to_path_buf()))
    {
        candidates.push(external_config_path(&dir));
    }
    candidates.push(external_config_path(&crate::resolve_platform_app_data_dir(
        app,
    )));
    candidates
}

#[cfg(test)]
fn external_config_candidates() -> Vec<std::path::PathBuf> {
    external_config_candidates_for(&ProjectConfig::default().app)
}

fn sync_downstream_runtime_policies(cfg: &ProjectConfig) {
    yezi_model::runtime_policy::set_installer_min_size_bytes(cfg.limits.installer_min_size_bytes());
    yezi_model::runtime_policy::sync_db_runtime_policy(
        yezi_model::runtime_policy::DbRuntimePolicy {
            detail_ttl_minutes: cfg.cache.detail_ttl_minutes,
            asset_max_mb: cfg.cache.asset_max_mb,
            asset_max_files: cfg.cache.asset_max_files,
            search_history_limit: cfg.limits.search_history_limit,
            view_history_limit: cfg.limits.view_history_limit,
            strict_errors: cfg.runtime.strict_errors,
            default_catalog_source_url: cfg.catalog.default_source_url.clone(),
            license_gate: cfg.license_gate.clone(),
        },
    );
}

pub fn get_project_config() -> &'static ProjectConfig {
    GLOBAL_CONFIG.get_or_init(|| {
        let mut compiled = ProjectConfig::default();
        if let Some(ch) = PROCESS_CHANNEL.get().copied() {
            compiled.app = compiled.app.with_channel(ch);
        }
        // 测试环境（含 yezi-core 集成测试与 yezi-gpui 测试，经 dev-dependency feature `test-isolated-config` 启用）
        // 隔离宿主机用户目录下的外部 yezi.toml，避免本机自定义项污染断言；
        // 外部覆写逻辑由 config::tests 针对临时目录与 load_external_config 独立验证。
        if cfg!(any(test, feature = "test-isolated-config")) {
            let _ = CONFIG_SOURCE.set("embedded".to_string());
            sync_downstream_runtime_policies(&compiled);
            return compiled;
        }
        #[cfg(windows)]
        let _guard = template::startup_guard().inspect_err(|err| {
            push_startup_warning(format!("配置启动锁不可用：{err}"));
        });
        let candidates = external_config_candidates_for(&compiled.app);
        for path in &candidates {
            if !path.is_file() {
                continue;
            }
            let parsed = template::open_config_file(path)
                .and_then(std::io::read_to_string)
                .map_err(|e| e.to_string())
                .and_then(|content| {
                    override_guard::load_external_config(&content, &compiled).inspect(|_| {
                        if let Some(value) =
                            override_guard::legacy_mirror_override(&content, &compiled)
                        {
                            let _ = LEGACY_MIRROR_OVERRIDE.set(value);
                        }
                    })
                });
            match parsed {
                Ok((effective, warnings)) => {
                    let _ = CONFIG_SOURCE.set(format!("external({})", path.display()));
                    for w in warnings {
                        push_startup_warning(w);
                    }
                    sync_downstream_runtime_policies(&effective);
                    return effective;
                }
                Err(reason) => {
                    push_startup_warning(format!(
                        "external config parse failed path='{}' reason={}",
                        path.display(),
                        crate::log_support::short_reason(&reason)
                    ));
                }
            }
        }
        let _ = CONFIG_SOURCE.set("embedded".to_string());
        sync_downstream_runtime_policies(&compiled);
        compiled
    })
}

/// 运行错误策略当前值（未配置 `runtime.strict_errors` 时按构建类型回退）。
pub fn is_strict_errors() -> bool {
    get_project_config().runtime.strict_errors
}

/// 有效超时：取统一配置中枢 `network.api_timeout_seconds`，0 视为未设置用 `fallback`。
pub fn api_timeout_or(fallback: std::time::Duration) -> std::time::Duration {
    let secs = get_project_config().network.api_timeout_seconds;
    if secs > 0 {
        std::time::Duration::from_secs(secs)
    } else {
        fallback
    }
}

/// 短探测使用自己的预算；全局 API 配置只能将它缩短。
pub fn api_timeout_capped(preferred: Duration) -> Duration {
    capped_timeout(get_project_config().network.api_timeout_seconds, preferred)
}

fn capped_timeout(secs: u64, preferred: Duration) -> Duration {
    if secs == 0 {
        preferred
    } else {
        preferred.min(Duration::from_secs(secs))
    }
}

/// 单次建连最多等两分钟；显式配置 0 时使用 5 秒兜底。
pub fn connect_timeout() -> Duration {
    effective_connect_timeout(get_project_config().network.connect_timeout_seconds)
}

fn effective_connect_timeout(secs: u64) -> Duration {
    Duration::from_secs(if secs == 0 { 5 } else { secs.min(120) })
}

#[cfg(test)]
mod channel_candidate_tests {
    use super::*;

    #[test]
    fn external_config_candidates_follow_effective_channel() {
        let stable = AppConfig {
            identifier: "com.yezi.app".to_string(),
            channel: ReleaseChannel::Stable,
        };
        let stable_cfg = external_config_candidates_for(&stable)
            .pop()
            .expect("stable user config candidate");
        let stable_parent = stable_cfg.parent().unwrap().to_string_lossy().into_owned();
        assert!(
            stable_parent.ends_with("com.yezi.app"),
            "stable channel must look up com.yezi.app config dir, got {stable_parent}"
        );

        let preview = stable.with_channel(ReleaseChannel::Preview);
        let preview_cfg = external_config_candidates_for(&preview)
            .pop()
            .expect("preview user config candidate");
        let preview_parent = preview_cfg.parent().unwrap().to_string_lossy().into_owned();
        assert!(
            preview_parent.ends_with("com.yezi.app.preview"),
            "preview channel must look up com.yezi.app.preview config dir, got {preview_parent}"
        );
    }
}
