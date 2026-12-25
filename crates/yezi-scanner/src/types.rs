use serde::{Deserialize, Serialize};
use yezi_model::CatalogItem;

/// 发现来源枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Registry,
    Scoop,
    Shortcut,
    Desktop,
    Appimage,
    MacosApp,
    PortableDir,
    SharedDir,
    CustomDir,
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl SourceKind {
    /// 来源是否为 Node 全局包管理器。
    pub fn is_node_pm(self) -> bool {
        NodePm::from_source_kind(self).is_some()
    }
}

/// Node 全局包管理器：同一处决定安装方式字符串、来源类型、升级/卸载参数与可复制命令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodePm {
    Npm,
    Pnpm,
    Yarn,
    Bun,
}

impl NodePm {
    pub const ALL: [NodePm; 4] = [NodePm::Npm, NodePm::Pnpm, NodePm::Yarn, NodePm::Bun];

    /// 按 `installed_apps.install_method` 解析（大小写与首尾空白不敏感）。
    pub fn from_method(method: &str) -> Option<Self> {
        let m = method.trim();
        Self::ALL
            .into_iter()
            .find(|pm| pm.as_method().eq_ignore_ascii_case(m))
    }

    pub fn from_source_kind(kind: SourceKind) -> Option<Self> {
        match kind {
            SourceKind::Npm => Some(Self::Npm),
            SourceKind::Pnpm => Some(Self::Pnpm),
            SourceKind::Yarn => Some(Self::Yarn),
            SourceKind::Bun => Some(Self::Bun),
            _ => None,
        }
    }

    /// 写入 `install_method` 的规范值，同时是可执行文件基名。
    pub fn as_method(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::Yarn => "yarn",
            Self::Bun => "bun",
        }
    }

    pub fn source_kind(self) -> SourceKind {
        match self {
            Self::Npm => SourceKind::Npm,
            Self::Pnpm => SourceKind::Pnpm,
            Self::Yarn => SourceKind::Yarn,
            Self::Bun => SourceKind::Bun,
        }
    }

    /// 全局升级至 `@latest` 的参数（不含定位全局目录的附加参数）。
    pub fn upgrade_args(self, pkg: &str) -> Vec<String> {
        self.upgrade_args_for(pkg, "latest")
    }

    pub fn upgrade_args_for(self, pkg: &str, version: &str) -> Vec<String> {
        let target = format!("{pkg}@{version}");
        let head: &[&str] = match self {
            Self::Npm => &["install", "-g"],
            Self::Pnpm => &["add", "-g"],
            Self::Yarn => &["global", "add"],
            Self::Bun => &["add", "-g"],
        };
        head.iter().map(|s| s.to_string()).chain([target]).collect()
    }

    /// 全局卸载参数（不含定位全局目录的附加参数）。
    pub fn uninstall_args(self, pkg: &str) -> Vec<String> {
        let head: &[&str] = match self {
            Self::Npm => &["uninstall", "-g"],
            Self::Pnpm => &["remove", "-g"],
            Self::Yarn => &["global", "remove"],
            Self::Bun => &["remove", "-g"],
        };
        head.iter()
            .map(|s| s.to_string())
            .chain([pkg.to_string()])
            .collect()
    }

    /// 可读、可复制的升级命令（展示用，从不交给 shell 执行）。
    pub fn manual_upgrade_command(self, pkg: &str) -> String {
        format!("{} {}", self.as_method(), self.upgrade_args(pkg).join(" "))
    }

    /// 可读、可复制的卸载命令（写入 `uninstall_command`，从不交给 shell 执行）。
    pub fn manual_uninstall_command(self, pkg: &str) -> String {
        format!(
            "{} {}",
            self.as_method(),
            self.uninstall_args(pkg).join(" ")
        )
    }
}

/// 置信度分级阈值常量
pub const MIN_QUALIFIED_SCORE: f32 = 0.45;
pub const TIER_HIGH_CONFIDENCE_THRESHOLD: f32 = 0.70;
pub const TIER_MEDIUM_CONFIDENCE_THRESHOLD: f32 = 0.55;

/// 置信度等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceTier {
    High,
    Medium,
    Low,
}

impl ConfidenceTier {
    pub fn from_score(score: f32) -> Self {
        if score >= TIER_HIGH_CONFIDENCE_THRESHOLD {
            Self::High
        } else if score >= TIER_MEDIUM_CONFIDENCE_THRESHOLD {
            Self::Medium
        } else {
            Self::Low
        }
    }
}

/// 匹配依据编码（前端按此映射文案）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchReason {
    ExactName,
    PrefixName,
    Alias,
    Executable,
    BundleId,
    InstallDir,
    Publisher,
    Version,
    RepositoryCoord,
    PortableDirId,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScannedRawApp {
    pub display_name: String,
    pub display_version: String,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub display_icon: Option<String>,
    pub uninstall_string: Option<String>,
    #[serde(default)]
    pub installed_at: Option<i64>,
    /// 系统侧的应用包标识：注册表卸载子键名（去 `_is1`，GUID 键不记）、Scoop 应用名、
    /// Linux `.desktop` 文件名、macOS `CFBundleIdentifier`、Node 包名或便携目录名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_key: Option<String>,
    /// 便携清单中的完整应用 ID，只用于本地匹配。导入时重新读取清单。
    #[serde(skip)]
    pub portable_owner: Option<String>,
    /// 发现来源。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<SourceKind>,
    /// 来自 `package.json` 的归一化仓库坐标或 URL。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_url: Option<String>,
    /// Node 包名（如 `@openai/codex`、`opencode-ai`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    /// CLI 主命令名（如 `codex`、`opencode`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_command: Option<String>,
    /// 来源是链接时程序本体的位置；这类程序由它自己更新，见 [`crate::linked`]。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_target: Option<String>,
}

/// 同一收录项下可切换的次优来源候选。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchedSourceCandidate {
    /// Opaque selector for a validated Debian launch entry, not a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deb_entry_choice: Option<String>,

    pub scanned: ScannedRawApp,
    pub local_version: String,
    pub confidence: f32,
    pub confidence_tier: ConfidenceTier,
    pub resolved_executable_path: Option<String>,
    #[serde(default)]
    pub match_reasons: Vec<MatchReason>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppMatchResult {
    /// Opaque selector for a validated Debian launch entry, not a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deb_entry_choice: Option<String>,

    pub scanned: ScannedRawApp,
    pub catalog_id: String,
    pub name: String,
    pub owner: String,
    pub repo: String,
    pub icon: String,
    pub icon_bg: String,
    pub description: String,
    pub local_version: String,
    pub catalog_version: String,
    pub confidence: f32,
    pub confidence_tier: ConfidenceTier,
    pub resolved_executable_path: Option<String>,
    /// 匹配依据编码。
    #[serde(default)]
    pub match_reasons: Vec<MatchReason>,
    /// 同应用命中的其余来源候选（供前端内联切换）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternative_sources: Vec<MatchedSourceCandidate>,
}

impl AppMatchResult {
    /// 主来源的候选视图。
    pub fn primary_candidate(&self) -> MatchedSourceCandidate {
        MatchedSourceCandidate {
            deb_entry_choice: self.deb_entry_choice.clone(),
            scanned: self.scanned.clone(),
            local_version: self.local_version.clone(),
            confidence: self.confidence,
            confidence_tier: self.confidence_tier,
            resolved_executable_path: self.resolved_executable_path.clone(),
            match_reasons: self.match_reasons.clone(),
        }
    }

    /// 以候选覆盖主来源字段（收录项字段与备选列表不变）。
    pub fn set_primary(&mut self, c: MatchedSourceCandidate) {
        self.deb_entry_choice = c.deb_entry_choice;
        self.scanned = c.scanned;
        self.local_version = c.local_version;
        self.confidence = c.confidence;
        self.confidence_tier = c.confidence_tier;
        self.resolved_executable_path = c.resolved_executable_path;
        self.match_reasons = c.match_reasons;
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportAppRequest {
    /// Opaque selector for a validated Debian launch entry, not a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deb_entry_choice: Option<String>,
    /// 扫描时链接指向的本体。仅用于拒绝过期选择，不作为安装路径或归属凭据。
    #[serde(
        rename = "expectedLinkTarget",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub expected_link_target: Option<String>,

    pub app_id: String,
    pub app_name: String,
    pub version: String,
    pub install_path: Option<String>,
    pub uninstall_command: Option<String>,
    #[serde(default)]
    pub installed_at: Option<i64>,
    /// `shared_dir` 表示所选来源必须仍在共享目录，落库方式由核心根据文件重新判断。
    #[serde(default)]
    pub install_method: Option<String>,
    #[serde(default)]
    pub package_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ScanOutcome {
    pub scanned_count: usize,
    pub unmanaged: Vec<AppMatchResult>,
}

#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub target_executables: Vec<String>,
    pub install_dirs: Vec<String>,
    pub search_subdirs: Vec<String>,
}

/// 判断标识符是否为安装包或压缩包资产名，而非安装后的主程序名（应用自身名称已含的词除外）。
pub fn is_installer_asset_identifier(ident: &str, repo: &str, app_name: &str) -> bool {
    let lower = ident.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if [".paf.exe", ".msi", ".zip", ".7z"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
    {
        return true;
    }
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    let owner_text = format!("{} {}", repo.to_lowercase(), app_name.to_lowercase());

    if ["setup", "installer"]
        .iter()
        .any(|kw| stem.contains(kw) && !owner_text.contains(kw))
    {
        return true;
    }
    if has_embedded_version(stem) && !has_embedded_version(&owner_text) {
        return true;
    }
    const PACKAGING_TOKENS: &[&str] = &[
        "install", "portable", "release", "x64", "x86", "x32", "amd64", "win32", "win64", "arm64",
        "aarch64", "mingw", "win", "windows",
    ];
    let owner_tokens: Vec<&str> = owner_text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect();
    stem.split(|c: char| !c.is_alphanumeric())
        .any(|t| PACKAGING_TOKENS.contains(&t) && !owner_tokens.contains(&t))
}

/// 是否内嵌 `数字[._]数字` 形态的版本段（`8.9.8`、`4_4_198`）。
fn has_embedded_version(s: &str) -> bool {
    s.as_bytes()
        .windows(3)
        .any(|w| w[0].is_ascii_digit() && (w[1] == b'.' || w[1] == b'_') && w[2].is_ascii_digit())
}

/// 当前平台原生标识中剔除安装包资产名后的主程序候选。
pub fn clean_native_identifiers(cat: &CatalogItem) -> Vec<String> {
    cat.get_native_identifiers()
        .into_iter()
        .filter(|id| !is_installer_asset_identifier(id, &cat.repo, &cat.name))
        .collect()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
/// 名称可直接作文件名候选（ASCII 字母数字与 `-_.+ `）时返回其 `.exe` 候选。
fn name_exe_candidates(name: &str) -> Vec<String> {
    let trimmed = name.trim();
    let shaped = !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | ' '));
    if shaped {
        exe_candidates(trimmed)
    } else {
        Vec::new()
    }
}

fn push_unique(out: &mut Vec<String>, extra: impl IntoIterator<Item = String>) {
    for e in extra {
        if !out.contains(&e) {
            out.push(e);
        }
    }
}

/// 生成可执行文件名候选。
fn exe_candidates(base: &str) -> Vec<String> {
    let lower = base.to_lowercase();
    let clean = lower.replace(['.', '-'], "");
    vec![
        format!("{}.exe", lower),
        format!("{}.exe", base),
        format!("{}.exe", clean),
        format!("{}64.exe", lower),
        format!("{}-x64.exe", lower),
    ]
}

/// Linux 裸名候选（无扩展名；与 `exe_candidates` 互补，Windows 行为不受影响）。
fn bare_candidates(base: &str) -> Vec<String> {
    let lower = base.to_lowercase();
    let clean = lower.replace(['.', '-'], "");
    let mut out = vec![lower.clone(), base.to_string(), clean];
    out.sort();
    out.dedup();
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

/// 当前平台裸名是否需要并入 `target_executables`（仅 Linux）。
fn needs_bare_candidates() -> bool {
    cfg!(target_os = "linux")
}

/// 默认搜索子目录。
fn default_search_subdirs() -> Vec<String> {
    vec![
        "bin".to_string(),
        "bin\\64bit".to_string(),
        "bin/64bit".to_string(),
        "bin\\x64".to_string(),
        "bin/x64".to_string(),
        "app".to_string(),
        "App".to_string(),
        "Core".to_string(),
    ]
}

/// 当前 Unix 秒级时间戳。
pub(crate) fn now_secs() -> i64 {
    yezi_model::now_secs()
}

impl From<&CatalogItem> for ScanConfig {
    fn from(cat: &CatalogItem) -> Self {
        // 精校主程序标识在前，repo/名称派生候选追加在后（id 为 owner/repo 坐标，仅以 repo 派生）。
        let mut target_executables = clean_native_identifiers(cat);
        #[cfg(target_os = "windows")]
        {
            push_unique(&mut target_executables, exe_candidates(&cat.repo));
            push_unique(&mut target_executables, name_exe_candidates(&cat.name));
        }
        #[cfg(not(target_os = "windows"))]
        {
            push_unique(&mut target_executables, bare_candidates(&cat.repo));
        }

        let mut install_dirs = cat.install_dirs.clone();
        if install_dirs.is_empty() {
            install_dirs = vec![cat.repo.clone(), cat.repo.to_lowercase(), cat.name.clone()];
        }

        let mut search_subdirs = cat.search_subdirs.clone();
        if search_subdirs.is_empty() {
            search_subdirs = default_search_subdirs();
        }

        Self {
            target_executables,
            install_dirs,
            search_subdirs,
        }
    }
}

impl From<&str> for ScanConfig {
    fn from(name: &str) -> Self {
        let mut target_executables = exe_candidates(name);
        // Linux 下并入裸名（/usr/bin/<token> 等无扩展名），Windows 保持纯 .exe 不变。
        if needs_bare_candidates() {
            for extra in bare_candidates(name) {
                if !target_executables.contains(&extra) {
                    target_executables.push(extra);
                }
            }
        }
        Self {
            target_executables,
            install_dirs: vec![name.to_string(), name.to_lowercase()],
            search_subdirs: default_search_subdirs(),
        }
    }
}

impl From<&String> for ScanConfig {
    fn from(name: &String) -> Self {
        Self::from(name.as_str())
    }
}
