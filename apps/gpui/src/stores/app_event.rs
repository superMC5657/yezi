//! 进程内强类型 UI 事件总线：`AppStore` 经 GPUI `EventEmitter<AppEvent>` 向各 Store / 视图广播。

use crate::theme::NoticeTone;
use gpui::SharedString;

/// 全局 Toast 投递载荷。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    pub text: SharedString,
    pub tone: NoticeTone,
}

impl ToastSpec {
    pub fn new(text: impl Into<SharedString>, tone: NoticeTone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }

    pub fn info(text: impl Into<SharedString>) -> Self {
        Self::new(text, NoticeTone::Info)
    }

    pub fn success(text: impl Into<SharedString>) -> Self {
        Self::new(text, NoticeTone::Success)
    }

    pub fn warning(text: impl Into<SharedString>) -> Self {
        Self::new(text, NoticeTone::Warning)
    }

    pub fn error(text: impl Into<SharedString>) -> Self {
        Self::new(text, NoticeTone::Error)
    }
}

/// 跨 Store / 视图通信的强类型进程内事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEvent {
    /// 本地自维护草稿/收录列表变更。
    CustomAppsChanged { app_id: Option<String> },
    /// 备份用户数据合并导入完成。
    DataImported,
    /// The imported settings have been read from Core and applied to the UI.
    ImportedSettingsReady,
    /// 导入弹窗写入了自定义扫描目录。
    CustomScanDirsChanged,
    /// GitHub OAuth 登录态或会话变更。
    OAuthChanged,
    RepositoryStar {
        app_id: String,
        starred: bool,
        stars: Option<u64>,
    },
    /// 指定应用详情内存缓存失效。
    DetailCacheInvalidate { app_id: String },
    /// 投递全局 Toast 提示。
    Toast(ToastSpec),
    /// 重置全局设备平台筛选为全选。
    ResetPlatformFilter,
    /// 清单同步或本地库覆盖变更导致全站目录需刷新。
    CatalogSynced,
    /// 本地/GitHub 推荐亲和度画像或偏好变更。
    AffinityUpdated,
    /// 主内容区滚动接近底部（距底 <= 320px），通知当前活动列表视图触发自动分页加载。
    ViewNearBottom { view: super::navigation::ViewType },
}

impl AppEvent {
    pub fn custom_apps_changed(app_id: Option<String>) -> Self {
        Self::CustomAppsChanged { app_id }
    }

    pub fn detail_cache_invalidate(app_id: impl Into<String>) -> Self {
        Self::DetailCacheInvalidate {
            app_id: app_id.into(),
        }
    }

    pub fn toast(text: impl Into<SharedString>, tone: NoticeTone) -> Self {
        Self::Toast(ToastSpec::new(text, tone))
    }

    /// 返回事件的稳定语义标识名（用于日志与诊断）。
    pub const fn event_name(&self) -> &'static str {
        match self {
            Self::CustomAppsChanged { .. } => "yezi:custom-apps-changed",
            Self::DataImported => "yezi:data-imported",
            Self::ImportedSettingsReady => "yezi:imported-settings-ready",
            Self::CustomScanDirsChanged => "yezi:custom-scan-dirs-changed",
            Self::RepositoryStar { .. } => "yezi:repository-star",
            Self::OAuthChanged => "yezi:oauth-changed",
            Self::DetailCacheInvalidate { .. } => "yezi:detail-cache-invalidate",
            Self::Toast(_) => "yezi:toast",
            Self::ResetPlatformFilter => "yezi:reset-platform-filter",
            Self::CatalogSynced => "yezi:catalog-synced",
            Self::AffinityUpdated => "yezi:affinity-updated",
            Self::ViewNearBottom { .. } => "yezi:view-near-bottom",
        }
    }
}
