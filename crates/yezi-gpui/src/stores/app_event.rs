//! 进程内强类型 UI 事件总线（替代基线 `window` CustomEvent）。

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

/// 跨 Store / 视图通信的 8 类强类型进程内事件（由 `AppStore` 经 GPUI `EventEmitter<AppEvent>` 广播）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppEvent {
    /// 本地自维护草稿/收录列表变更（替代 `yezi:custom-apps-changed`）。
    CustomAppsChanged { app_id: Option<String> },
    /// 备份用户数据合并导入完成（替代 `yezi:data-imported`）。
    DataImported,
    /// GitHub OAuth 登录态或会话变更（替代 `yezi:oauth-changed`）。
    OAuthChanged,
    /// 指定应用详情内存缓存失效（替代 `yezi:detail-cache-invalidate`）。
    DetailCacheInvalidate { app_id: String },
    /// 投递全局 Toast 提示（替代 `yezi:toast`）。
    Toast(ToastSpec),
    /// 重置全局设备平台筛选为全选（替代 `yezi:reset-platform-filter`）。
    ResetPlatformFilter,
    /// 清单同步或本地库覆盖变更导致全站目录需刷新（替代 `yezi:catalog-synced`）。
    CatalogSynced,
    /// 本地/GitHub 推荐亲和度画像或偏好变更（替代 `yezi:affinity-updated`）。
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

    /// 返回事件对应的基线语义标识名（用于日志与诊断）。
    pub const fn event_name(&self) -> &'static str {
        match self {
            Self::CustomAppsChanged { .. } => "yezi:custom-apps-changed",
            Self::DataImported => "yezi:data-imported",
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
