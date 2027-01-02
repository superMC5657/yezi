use serde::{Deserialize, Serialize};

/// `AppSummary` / `AppDetail` 公共子结构（单一来源，新增公共字段只改此处）。
/// 两结构经 `#[serde(flatten)]` 内嵌，序列化仍为平面 JSON，IPC 与缓存契约不变；
/// Rust 侧访问经 `x.core.<field>`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppCore {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_en: Option<String>,
    pub owner: String,
    pub repo: String,
    pub icon: String,
    pub icon_bg: String,
    pub description: String,
    pub stars: u64,
    pub forks: u64,
    pub license: String,
    pub latest_version: String,
    pub category: String,
    pub category_name: String,
    pub is_verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forge_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    pub platforms: Vec<String>,
    /// 收录态（后端目录投影时盖章）：`Some(true)` 表示远端精选或本地收录命中。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_cataloged: Option<bool>,
    /// 目录来源：`remote`（远端精选）/ `local`（本地收录补位），未收录即缺席。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// 本地收录行状态（`collected` 系），仅供徽标判定，远端行为缺席。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// 收录时间（YYYY-MM-DD 格式，来自 catalog.json added_at 或本地 custom_apps 投影）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added_at: Option<String>,
    /// 收录清单记录的最新 Release 发布日期（UTC `YYYY-MM-DD`），随清单同步更新。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    /// 可替代的商业/闭源软件名称（去重合并后透传，空时不序列化）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSummary {
    #[serde(flatten)]
    pub core: AppCore,
}

/// Local advisory state, never an authorization to change files or packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionAvailability {
    Available,
    RequiresInspection,
    WrongPlatform,
    WrongArchitecture,
    UnsupportedFormat,
    RequiresWindowsAppInstaller,
    MissingPackageTool,
    MissingAuthorizationTool,
    MissingRemovalHelper,
    RequiresSystemRpmUpdate,
}
impl ActionAvailability {
    pub fn code(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::RequiresInspection => "requires_inspection",
            Self::WrongPlatform => "wrong_platform",
            Self::WrongArchitecture => "wrong_architecture",
            Self::UnsupportedFormat => "unsupported_format",
            Self::RequiresWindowsAppInstaller => "requires_windows_app_installer",
            Self::MissingPackageTool => "missing_package_tool",
            Self::MissingAuthorizationTool => "missing_authorization_tool",
            Self::RequiresSystemRpmUpdate => "requires_system_rpm_update",
            Self::MissingRemovalHelper => "missing_removal_helper",
        }
    }
    pub fn can_attempt(self) -> bool {
        matches!(self, Self::Available | Self::RequiresInspection)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseActions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed_package_choice: Option<[u8; 32]>,
    /// Core-projected default primary asset decision for this host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_selected: Option<bool>,
    pub install: ActionAvailability,
    pub update: ActionAvailability,
    pub download: ActionAvailability,
    pub uninstall: ActionAvailability,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    /// Stable upstream asset identity (a decimal string to preserve all GitHub IDs in JS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream_id: Option<String>,
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub os: String,
    pub arch: String,
    pub kind: String,
    /// 后端按宿主平台与仓库名择出的首选资产（至多一个）；前端在同分资产间据此打破平局。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
    /// Recomputed locally after loading persisted or remote release metadata.
    #[serde(skip_deserializing, default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<ReleaseActions>,
}

/// 构建资产的官方 SHA-256 依据。摘要值仍由同名 ReleaseAsset 持有。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetChecksum {
    Available,
    Absent,
    Conflict,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseRecord {
    /// 旧缓存未区分无摘要和清单获取失败，必须重新读取发布信息。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apk_checksums: Option<std::collections::BTreeMap<String, AssetChecksum>>,
    /// 过滤前的附件总数。旧缓存没有该字段时，空索引不能证明没有附件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_count: Option<usize>,
    /// REST 与 GraphQL 共用节点 ID，无节点 ID 的 REST 资产保留数字 ID。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub asset_ids: std::collections::BTreeMap<String, String>,
    pub repo: String,
    pub id: Option<String>,
    pub page: Option<String>,
    pub date: Option<String>,
    pub status: ReleaseStatus,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStatus {
    Available,
    Unavailable,
    Empty,
    NoMatch,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_target: Option<SharedReleaseTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<ReleaseRecord>,
    #[serde(flatten)]
    pub core: AppCore,
    pub changelog: String,
    pub readme_markdown: String,
    /// README 多语言变体：`get_readme_variants` 按需回填，缺失即 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readme_variants: Option<Vec<ReadmeVariant>>,
    pub releases: Vec<ReleaseAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_at: Option<i64>,
    /// `Some(true)` 表示瞬时失败降级返回；真实零发布时保持 `None` 以与失败态区分。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_stale: Option<bool>,
    /// 是否为私有仓库（登出 / 401 失效时据此清理私有详情与前端富卡池）。
    #[serde(default)]
    pub is_private: bool,
}

impl AppDetail {
    /// 目录默认版本不能替代正式发布的身份和版本。
    pub fn has_confirmed_release(&self) -> bool {
        !self.core.latest_version.trim().is_empty()
            && self.release.as_ref().is_some_and(|record| {
                record.status == ReleaseStatus::Available
                    && record.id.as_deref().is_some_and(|id| !id.trim().is_empty())
            })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadmeVariant {
    pub lang: String,
    pub path: String,
    pub markdown: String,
    /// 从托管源读到这份正文的时间。早期缓存没有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_at: Option<i64>,
}

#[cfg(test)]
mod app_core_tests {
    use super::*;

    #[test]
    fn app_summary_detail_serialize_flat_and_deserialize_legacy_payload() {
        let detail = AppDetail {
            release_target: None,
            release: None,
            core: AppCore {
                id: "o/r".to_string(),
                name: "n".to_string(),
                description_en: Some("en".to_string()),
                owner: "o".to_string(),
                repo: "r".to_string(),
                icon: "i".to_string(),
                icon_bg: "g".to_string(),
                description: "d".to_string(),
                stars: 1,
                forks: 2,
                license: "MIT".to_string(),
                latest_version: "v1".to_string(),
                category: "dev".to_string(),
                category_name: "dev".to_string(),
                is_verified: false,
                forge: Some("github".to_string()),
                forge_host: Some("github.com".to_string()),
                homepage: None,
                platforms: vec!["windows".to_string()],
                is_cataloged: Some(true),
                source: Some("local".to_string()),
                status: Some("collected".to_string()),
                added_at: Some("2026-10-22".to_string()),
                released_at: Some("2026-12-21".to_string()),
                alternatives: Vec::new(),
            },
            changelog: "c".to_string(),
            readme_markdown: "m".to_string(),
            readme_variants: None,
            releases: vec![],
            cached_at: None,
            is_stale: None,
            is_private: true,
        };
        let summary = AppSummary {
            core: detail.core.clone(),
        };

        let sv: serde_json::Value = serde_json::to_value(&summary).unwrap();
        let dv: serde_json::Value = serde_json::to_value(&detail).unwrap();
        assert!(
            sv.get("core").is_none(),
            "AppSummary 序列化出现 core 包装键"
        );
        assert!(dv.get("core").is_none(), "AppDetail 序列化出现 core 包装键");
        assert_eq!(sv["id"], "o/r");
        assert_eq!(sv["status"], "collected");
        assert_eq!(sv["is_cataloged"], true);
        assert_eq!(dv["changelog"], "c");
        assert_eq!(dv["is_private"], true);

        // 平面载荷（无 core 键、缺 Option 字段）经同一反序列化入口原样可读。
        let legacy_summary: AppSummary = serde_json::from_str(
            r#"{"id":"o/r","name":"n","owner":"o","repo":"r","icon":"i","icon_bg":"g",
                "description":"d","stars":1,"forks":2,"license":"MIT","latest_version":"v1",
                "category":"dev","category_name":"dev","is_verified":false,"platforms":["windows"]}"#,
        )
        .unwrap();
        assert_eq!(legacy_summary.core.id, "o/r");
        assert_eq!(legacy_summary.core.is_cataloged, None);
        assert_eq!(legacy_summary.core.source, None);
        let legacy_detail: AppDetail = serde_json::from_str(
            r#"{"id":"o/r","name":"n","owner":"o","repo":"r","icon":"i","icon_bg":"g",
                "description":"d","stars":1,"forks":2,"license":"MIT","latest_version":"v1",
                "category":"dev","category_name":"dev","is_verified":false,"platforms":["windows"],
                "changelog":"c","readme_markdown":"m","releases":[]}"#,
        )
        .unwrap();
        assert_eq!(legacy_detail.core.latest_version, "v1");
        assert_eq!(legacy_detail.is_stale, None);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadmeVariantsResponse {
    pub variants: Vec<ReadmeVariant>,
    /// 有语言没有读到的原因。此时客户端不应缓存，下次打开重新读取。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<crate::FetchErrorKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSourceFailureReason {
    Address,
    Manifest,
    License,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSourceFailure {
    /// 0 表示主清单，额外清单按设置列表从 1 开始编号，不回显用户地址。
    pub index: usize,
    pub reason: CatalogSourceFailureReason,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncCatalogResult {
    #[serde(default)]
    pub failures: Vec<CatalogSourceFailure>,
    #[serde(default)]
    pub all_failed: bool,
    #[serde(default)]
    pub failed_sources: usize,
    #[serde(default)]
    pub graduated: Vec<String>,
    pub updated: bool,
    pub count: usize,
    pub message: String,
}

/// 仅确认过的响应才能覆盖平台事实。降级数据即使带有平台也只参与临时展示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformOutcome {
    Known,
    ConfirmedOther,
    TemporaryOther,
}

impl PlatformOutcome {
    pub fn classify(result: Option<&PlatformsLiteResult>) -> Self {
        match result {
            Some(row) if row.is_stale != Some(true) => {
                if row.platforms.is_empty() {
                    Self::ConfirmedOther
                } else {
                    Self::Known
                }
            }
            _ => Self::TemporaryOther,
        }
    }
}

/// 平台轻量查询的原始响应，空平台是否已确认由 PlatformOutcome 判定。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformsLiteResult {
    pub id: String,
    /// 此结果需要在凭据失效时从列表镜像中清除。
    #[serde(default)]
    pub is_private: bool,
    pub platforms: Vec<String>,
    pub from_cache: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_stale: Option<bool>,
}

/// 已安装应用版本号来源：静态权威来源（`auto`）、手动 `--version` 探测（`probed`）或手动填写（`manual`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionSource {
    #[default]
    Auto,
    Probed,
    Manual,
}

impl VersionSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Probed => "probed",
            Self::Manual => "manual",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw.trim() {
            "probed" => Self::Probed,
            "manual" => Self::Manual,
            _ => Self::Auto,
        }
    }

    pub const fn is_editable(self) -> bool {
        matches!(self, Self::Manual | Self::Probed)
    }
}

impl<'de> Deserialize<'de> for VersionSource {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|s| Self::from_db(&s))
    }
}

/// 入站安装/更新意图（缺省或未知值归一为 `Auto`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    Install,
    Update,
    #[default]
    Auto,
}

impl InstallMode {
    pub fn from_opt(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "install" => Self::Install,
            "update" => Self::Update,
            _ => Self::Auto,
        }
    }
}

/// 新装时程序放在哪里（缺省或未知值归一为 `Portable`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallPlacement {
    /// 解压成这个应用单独的文件夹
    #[default]
    Portable,
    /// 只把程序文件放进与其他程序共用的目录
    Shared,
}

impl InstallPlacement {
    pub fn from_opt(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("shared") => Self::Shared,
            _ => Self::Portable,
        }
    }
}

/// 规划新装位置所需的发布资产信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstallLocationAsset {
    pub name: String,
    pub kind: String,
    pub os: String,
}

impl From<&ReleaseAsset> for InstallLocationAsset {
    fn from(asset: &ReleaseAsset) -> Self {
        Self {
            name: asset.name.clone(),
            kind: asset.kind.clone(),
            os: asset.os.clone(),
        }
    }
}

/// 新装会落到的目录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstallDirPreview {
    pub path: String,
    /// 一行放得下的写法，只用来显示
    pub short: String,
}

/// 已安装应用归属域（持久化于 `installed_apps.install_scope`），界定更新落盘与卸载清理边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallScope {
    YeziPortable,
    ExternalInplace,
    SystemInstaller,
    MacosApp,
    NodePm,
    /// 共享目录里的链接，本体由它自己的更新程序换版本；YeZi 只读取版本与启动
    SelfManaged,
}

impl InstallScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::YeziPortable => "yezi_portable",
            Self::ExternalInplace => "external_inplace",
            Self::SystemInstaller => "system_installer",
            Self::MacosApp => "macos_app",
            Self::NodePm => "node_pm",
            Self::SelfManaged => "self_managed",
        }
    }

    /// `system_import` 纳管记录的归属域：带官方卸载命令视为系统安装，否则为外部原地应用。
    pub fn for_system_import(uninstall_command: Option<&str>) -> Self {
        if uninstall_command.is_some_and(|s| !s.trim().is_empty()) {
            Self::SystemInstaller
        } else {
            Self::ExternalInplace
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "yezi_portable" => Some(Self::YeziPortable),
            "external_inplace" => Some(Self::ExternalInplace),
            "system_installer" => Some(Self::SystemInstaller),
            "macos_app" => Some(Self::MacosApp),
            "node_pm" => Some(Self::NodePm),
            "self_managed" => Some(Self::SelfManaged),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for InstallScope {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::from_db(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown install_scope: {s}")))
    }
}

fn deserialize_install_scope_opt<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<InstallScope>, D::Error> {
    let opt = Option::<String>::deserialize(deserializer)?;
    Ok(opt.as_deref().and_then(InstallScope::from_db))
}

impl InstalledApp {
    /// 由它自己更新的程序：不检查更新，也不由 YeZi 安装、更新或卸载。
    pub fn is_self_managed(&self) -> bool {
        self.install_scope == Some(InstallScope::SelfManaged)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledApp {
    pub app_id: String,
    pub app_name: String,
    pub version: String,
    #[serde(default)]
    pub version_source: VersionSource,
    pub installed_at: i64,
    pub install_method: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_install_scope_opt"
    )]
    pub install_scope: Option<InstallScope>,
    pub install_path: String,
    pub asset_name: String,
    pub asset_sha256: String,
    pub uninstall_command: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_bg: Option<String>,
}

/// 同一次发布的资产凭据。详情、安装请求与重试任务共享它，校验时只借用内容。
pub type SharedReleaseTarget = std::sync::Arc<ReleaseTarget>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseTarget {
    /// 默认安装仍走自动规划，但规划结果必须是展示的主资产。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_asset: Option<String>,
    /// 更新检查取得的完整资产身份。缺页、歧义或缺 ID 均不能授权自动更新。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidates: Option<std::collections::BTreeMap<String, String>>,
    pub app_id: String,
    pub repo: String,
    pub id: String,
    pub tag: String,
    /// 轻量检查已确认的构建摘要，按原始文件名核对。
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub digests: std::collections::BTreeMap<String, String>,
    /// 来源为详情时逐文件绑定上游 ID、大小、地址及校验证据。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<std::collections::BTreeMap<String, String>>,
}

/// 发现、持久化与报告共用同一份检查结果。可变的提交状态由持久化行单独持有。
pub type SharedUpdateItem = std::sync::Arc<UpdateItem>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_target: Option<SharedReleaseTarget>,
    pub app_id: String,
    pub app_name: String,
    pub current_version: String,
    pub latest_version: String,
    pub changelog: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub icon_bg: Option<String>,
}

/// 下载/安装任务在核心侧的生命周期状态；序列化为 snake_case 字符串（IPC 与快照契约）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Downloading,
    Verifying,
    Installing,
    Verified,
    CompletedUnverified,
    InstallNeedsVerification,
    RestartRequired,
    Cancelled,
    Error,
    Tampered,
}

impl DownloadState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Installing => "installing",
            Self::Verified => "verified",
            Self::CompletedUnverified => "completed_unverified",
            Self::InstallNeedsVerification => "install_needs_verification",
            Self::RestartRequired => "restart_required",
            Self::Cancelled => "cancelled",
            Self::Error => "error",
            Self::Tampered => "tampered",
        }
    }

    /// 是否为终态（`verified` / `completed_unverified` / `cancelled` / `error` / `tampered`）。
    pub const fn is_terminal(self) -> bool {
        !matches!(self, Self::Downloading | Self::Verifying | Self::Installing)
    }

    /// 是否为成功完成态（`verified` / `completed_unverified`）。
    pub const fn is_completed(self) -> bool {
        matches!(self, Self::Verified | Self::CompletedUnverified)
    }

    /// 是否为失败态（`error` / `tampered`）。
    pub const fn is_failure(self) -> bool {
        matches!(self, Self::Error | Self::Tampered)
    }
}

impl std::fmt::Display for DownloadState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq<&str> for DownloadState {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

#[cfg(test)]
mod download_state_tests {
    use super::DownloadState;

    #[test]
    fn download_state_serializes_as_legacy_snake_case_strings() {
        for (state, wire) in [
            (DownloadState::Downloading, "downloading"),
            (DownloadState::Verifying, "verifying"),
            (DownloadState::Installing, "installing"),
            (DownloadState::Verified, "verified"),
            (DownloadState::CompletedUnverified, "completed_unverified"),
            (DownloadState::Cancelled, "cancelled"),
            (DownloadState::Error, "error"),
            (
                DownloadState::InstallNeedsVerification,
                "install_needs_verification",
            ),
            (DownloadState::RestartRequired, "restart_required"),
            (DownloadState::Tampered, "tampered"),
        ] {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{wire}\""));
            assert_eq!(serde_json::from_str::<DownloadState>(&json).unwrap(), state);
            assert_eq!(state.as_str(), wire);
            assert_eq!(
                state.is_terminal(),
                !matches!(wire, "downloading" | "verifying" | "installing")
            );
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadProgressPayload {
    /// Opaque shell correlation only. Never used to authorize an install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt_id: Option<u64>,
    pub task_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub speed_bytes_per_sec: u64,
    pub state: DownloadState,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
}

/// 下载任务状态快照（供 `DownloadRegistry::snapshot` 与 `CoreRuntime::resync_snapshot` 重建状态）。
/// 内嵌 [`DownloadProgressPayload`] 并经 `#[serde(flatten)]` 保持平面 JSON 线缆契约不变。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadTask {
    #[serde(flatten)]
    pub progress: DownloadProgressPayload,
    /// Set only after a pending external deployment is independently observed and committed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub install_reconciled: bool,
    pub updated_at: i64,
}

impl DownloadTask {
    pub fn from_progress(progress: DownloadProgressPayload, updated_at: i64) -> Self {
        Self {
            progress,
            install_reconciled: false,
            updated_at,
        }
    }

    /// 任务是否已进入终态（`verified` / `completed_unverified` / `cancelled` / `error` / `tampered`）。
    pub fn is_terminal(&self) -> bool {
        self.progress.state.is_terminal()
    }
}

impl std::ops::Deref for DownloadTask {
    type Target = DownloadProgressPayload;

    fn deref(&self) -> &Self::Target {
        &self.progress
    }
}

impl std::ops::DerefMut for DownloadTask {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.progress
    }
}

#[cfg(test)]
mod download_task_wire_tests {
    use super::*;

    #[test]
    fn download_task_serializes_flat_and_roundtrips_wire_json() {
        let task = DownloadTask::from_progress(
            DownloadProgressPayload {
                attempt_id: None,
                task_id: "acme/tool".to_string(),
                downloaded_bytes: 512,
                total_bytes: 1024,
                speed_bytes_per_sec: 128,
                state: DownloadState::Verified,
                message: Some("ok".to_string()),
                file_name: Some("tool.zip".to_string()),
            },
            1_700_000_000,
        );

        let val = serde_json::to_value(&task).unwrap();
        assert!(
            val.get("progress").is_none(),
            "DownloadTask 序列化不得出现 progress 包装键"
        );
        assert_eq!(val["task_id"], "acme/tool");
        assert_eq!(val["downloaded_bytes"], 512);
        assert_eq!(val["total_bytes"], 1024);
        assert_eq!(val["speed_bytes_per_sec"], 128);
        assert_eq!(val["state"], "verified");
        assert_eq!(val["message"], "ok");
        assert_eq!(val["file_name"], "tool.zip");
        assert_eq!(val["updated_at"], 1_700_000_000);

        let decoded: DownloadTask = serde_json::from_value(val).unwrap();
        assert_eq!(decoded, task);
        assert_eq!(decoded.task_id, "acme/tool");
        assert!(decoded.is_terminal());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateRule {
    pub app_id: String,
    pub skipped_version: Option<String>,
    pub is_frozen: bool,
    pub is_hidden: bool,
    pub updated_at: i64,
}

/// GitHub 账户角色类型（对应 REST `/users/{login}` 的 `type` 字段）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GitHubAccountType {
    #[default]
    User,
    Organization,
    Bot,
    Mannequin,
    Enterprise,
    Unknown,
}

impl GitHubAccountType {
    pub fn from_github_type(raw: Option<&str>) -> Self {
        let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::User;
        };
        if trimmed.eq_ignore_ascii_case("User") {
            Self::User
        } else if trimmed.eq_ignore_ascii_case("Organization") {
            Self::Organization
        } else if trimmed.eq_ignore_ascii_case("Bot") {
            Self::Bot
        } else if trimmed.eq_ignore_ascii_case("Mannequin") {
            Self::Mannequin
        } else if trimmed.eq_ignore_ascii_case("Enterprise") {
            Self::Enterprise
        } else {
            Self::Unknown
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperProfile {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: String,
    pub html_url: String,
    pub bio: Option<String>,
    pub company: Option<String>,
    pub blog: Option<String>,
    pub location: Option<String>,
    pub public_repos: u64,
    pub followers: u64,
    pub following: u64,
    pub repos: Vec<DeveloperRepoItem>,
    /// 列表截断标记：仓库列表单次拉取 `DEVELOPER_REPOS_PAGE_SIZE` 条无翻页，
    /// `public_repos` 大于实际返回行数即 `true`——前端据此标注截断，不伪装全量。
    #[serde(default)]
    pub repos_truncated: bool,
    /// 离线或限流降级标记：`true` 表示 `/users/{dev}` 未成功拉取，仅展示本地目录兜底数据。
    #[serde(default)]
    pub is_offline_fallback: bool,
    /// GitHub 账户角色类型（`User` / `Organization` / `Bot` / `Mannequin` / `Enterprise` / `Unknown`）。
    #[serde(default)]
    pub account_type: GitHubAccountType,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeveloperRepoItem {
    pub id: String,
    pub name: String,
    pub full_name: String,
    pub description: Option<String>,
    pub html_url: String,
    pub stars: u64,
    pub forks: u64,
    pub language: Option<String>,
    pub has_releases: bool,
    pub in_catalog: bool,
    pub latest_release_tag: Option<String>,
    #[serde(default)]
    pub is_fork: bool,
    #[serde(default)]
    pub is_archived: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pushed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_en: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    #[serde(default)]
    pub is_verified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Star 列表单页：按 Star 时间倒序的应用卡片；已收录行带收录标记，未收录行由仓库 JSON 本地组卡。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarredPageResult {
    pub rows: Vec<AppSummary>,
    pub has_more: bool,
    /// 网络或限流失败时回退了本地旧载荷（`Some(true)`）；正常结果省略。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_stale: Option<bool>,
    /// 本页 `repo_card_cache` 已确认无可安装资产（平台为空）的未收录行规范 id。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirmed_other_ids: Vec<String>,
    /// 本页私有仓库的规范 id。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub private_ids: Vec<String>,
}

/// 单仓富卡新鲜窗口：12 小时内的完整卡片可免除 enrich / 平台推导网络请求。
pub const REPO_CARD_FRESH_TTL_SECS: i64 = 12 * 3600;

/// 详情回退没有元数据时间（0），未来戳和恰好到期的卡片也只可展示，不可免刷新。
pub fn repo_card_is_fresh(updated_at: i64, now_secs: i64) -> bool {
    updated_at > 0 && (0..REPO_CARD_FRESH_TTL_SECS).contains(&now_secs.saturating_sub(updated_at))
}

/// 按 id 批量水合的单仓富卡（`get_repo_cards_batch`）：收录项投影目录元数据，
/// 未收录项来自 `repo_card_cache`（叠加确认图标并盖收录章）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HydratedRepoCard {
    pub summary: AppSummary,
    pub confirmed_other: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_private: bool,
    /// 完整卡片元数据写入时间（秒）；仅详情缓存回退命中时为 0。
    pub updated_at: i64,
}

/// 在线搜索列表快照条目（纯透存：`payload_json` 原样往返，新鲜度由前端判定）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchListCacheEntry {
    pub payload_json: String,
    pub cached_at: i64,
    /// 本页含私有仓库：前端由快照回填 L1 时据此保留标记，登出随之清除。
    #[serde(default)]
    pub has_private: bool,
}

/// Star 同步快照条目（纯透存：`payload_json` 原样往返，`cached_at` 为落库秒级时间戳，新鲜度由前端判定）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarredFeedCacheEntry {
    pub payload_json: String,
    pub cached_at: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuotaResource {
    #[default]
    Core,
    Search,
    Graphql,
}

impl QuotaResource {
    pub fn key(self, host: &str) -> String {
        let host = host.to_ascii_lowercase();
        match self {
            Self::Core => host,
            Self::Search => format!("{host}#search"),
            Self::Graphql => format!("{host}#graphql"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostQuotaEvent {
    pub host: String,
    #[serde(default)]
    pub resource: QuotaResource,
    pub rate_limit_remaining: Option<u32>,
    pub rate_limit_limit: Option<u32>,
    pub rate_limit_reset: Option<i64>,
    /// In-process observation position. Never part of the existing IPC payload.
    #[serde(skip)]
    pub revision: u64,
}

/// 关注的应用：应用内更新通知订阅。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchedApp {
    pub app_id: String,
    pub added_at: i64,
    pub last_notified_version: Option<String>,
    /// 收录标记：写入时按内存目录判定并持久化，缺省按启动回填校准；
    /// 前端据此决定走收录库还是 `app_details` 读卡（`default` 兼容缺省该字段的快照）。
    #[serde(default)]
    pub is_cataloged: bool,
}

/// 收藏条目（含收录标记）：`get_favorite_entries` 返回形状；
/// `get_favorites` 返回 `Vec<String>`（不含收录标记的轻量形状）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FavoriteEntry {
    pub app_id: String,
    /// 收录标记：语义与 `WatchedApp::is_cataloged` 一致。
    #[serde(default)]
    pub is_cataloged: bool,
    pub favorited_at: i64,
}

/// 应用内关注更新通知事件（`yezi://watch-updated`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchUpdatedPayload {
    pub app_id: String,
    pub version: String,
}

/// 已确认（「知道了」）的关注提醒：规则管理中可恢复。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WatchDismissedEntry {
    pub app_id: String,
    pub version: String,
    pub dismissed_at: i64,
}

/// OAuth Device 轮询结果：`pending` | `authorized` | `expired` | `denied` | `error`。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DevicePollResult {
    /// 本次 pending 要求累加的等待秒数；缺省沿用上一次间隔。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_increment_secs: Option<u64>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// 用户数据导入结果（合并式，仅计数）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportUserDataResult {
    pub favorites_added: usize,
    pub watched_added: usize,
    pub settings_applied: usize,
    /// 按备份条目计数（含成功更新的同 ID 草稿），不代表新增行数。
    #[serde(default)]
    pub custom_apps_restored: usize,
    /// 格式不符或未通过草稿校验的条目，未尝试写入。
    #[serde(default)]
    pub custom_apps_skipped: usize,
    /// 格式与草稿校验通过，但未能保存的条目。
    #[serde(default)]
    pub custom_apps_failed: usize,
    /// custom_apps 存在但不是数组，此时无法统计条目数。
    #[serde(default)]
    pub custom_apps_invalid: bool,
}

pub use crate::deeplink::DeepLinkAction;

#[test]
fn repo_card_age_requires_known_non_future_source_before_expiry() {
    let now = 1_700_000_000;
    assert!(!repo_card_is_fresh(0, 1));
    assert!(!repo_card_is_fresh(-1, 1));
    assert!(!repo_card_is_fresh(now + 1, now));
    assert!(repo_card_is_fresh(now, now));
    assert!(repo_card_is_fresh(now - 43_199, now));
    assert!(!repo_card_is_fresh(now - 43_200, now));
}

#[test]
fn oauth_device_poll_increment_is_optional_on_the_wire() {
    let pending = serde_json::json!({"status": "pending", "message": "fixture"});
    let mut result: DevicePollResult = serde_json::from_value(pending.clone()).unwrap();
    assert_eq!(result.retry_after_increment_secs, None);
    assert_eq!(serde_json::to_value(&result).unwrap(), pending);

    result.retry_after_increment_secs = Some(5);
    let wire = serde_json::to_value(result).unwrap();
    assert_eq!(wire["status"], "pending");
    assert_eq!(wire["retry_after_increment_secs"], 5);
}
