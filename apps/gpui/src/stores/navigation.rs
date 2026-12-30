//! 合法 10 视图导航、视图内落点、滚动位置记忆与弹窗指令栈。

use std::collections::HashMap;
use std::path::PathBuf;

/// 全部合法视图，顺序即侧边栏渲染顺序。
pub const VIEW_TYPES: [ViewType; 10] = [
    ViewType::Home,
    ViewType::Latest,
    ViewType::Categories,
    ViewType::Trends,
    ViewType::Launchpad,
    ViewType::Installed,
    ViewType::Favorites,
    ViewType::Pending,
    ViewType::Plugins,
    ViewType::Settings,
];

/// 主窗口 10 个一级视图。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum ViewType {
    #[default]
    Home,
    Latest,
    Categories,
    Trends,
    Launchpad,
    Pending,
    Installed,
    Favorites,
    Plugins,
    Settings,
}

impl ViewType {
    /// 稳定路由字符串（`"home"` .. `"settings"`），用于深链 `yezi://view/<id>` 与持久化。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Latest => "latest",
            Self::Categories => "categories",
            Self::Trends => "trends",
            Self::Launchpad => "launchpad",
            Self::Pending => "pending",
            Self::Installed => "installed",
            Self::Favorites => "favorites",
            Self::Plugins => "plugins",
            Self::Settings => "settings",
        }
    }

    /// 严格解析现行视图名（未知值与别名均返回 `None`）。
    pub fn from_str_strict(raw: &str) -> Option<Self> {
        match raw.trim() {
            "home" => Some(Self::Home),
            "latest" => Some(Self::Latest),
            "categories" => Some(Self::Categories),
            "trends" => Some(Self::Trends),
            "launchpad" => Some(Self::Launchpad),
            "pending" => Some(Self::Pending),
            "installed" => Some(Self::Installed),
            "favorites" => Some(Self::Favorites),
            "plugins" => Some(Self::Plugins),
            "settings" => Some(Self::Settings),
            _ => None,
        }
    }
}

/// 视图内的二次落点聚焦指令。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ViewFocus {
    /// 「我的应用」->「有更新」筛选签。
    Updates,
    /// 「设置」-> 推荐隐私分区。
    SettingsAffinity,
    /// 「设置」-> GitHub 账号分区。
    SettingsAccount,
    /// 「广场」-> 高亮特定应用卡片。
    LaunchpadItem,
    /// 「收录」->「草稿」标签页。
    PendingDrafts,
    /// 「插件」->「内置」标签页。
    BuiltinPlugins,
}

/// 外部入口（如深链 `yezi://view/...`）解析出的视图目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewTarget {
    pub view: ViewType,
    pub focus: Option<ViewFocus>,
}

/// 外部字符串转视图目标：先认现行 10 视图，再认别名（`updates` -> `installed` + `Updates`），其余返回 `None`。
pub fn resolve_view_target(raw: &str) -> Option<ViewTarget> {
    if let Some(view) = ViewType::from_str_strict(raw) {
        return Some(ViewTarget { view, focus: None });
    }
    match raw.trim() {
        "updates" => Some(ViewTarget {
            view: ViewType::Installed,
            focus: Some(ViewFocus::Updates),
        }),
        _ => None,
    }
}

/// 安装确认安全门禁类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallConfirmKind {
    DeepLink,
    UnverifiedAsset {
        gate_id: u64,
        asset_name: Option<String>,
        custom_install_dir: Option<PathBuf>,
        is_update: bool,
    },
}

/// 安装确认弹窗请求上下文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallConfirmRequest {
    pub app_id: String,
    pub kind: InstallConfirmKind,
}

/// 从应用正文打开的插件设置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginSetup {
    /// 一个插件的设置表单，保存后回到原文。
    Plugin(String),
    /// AI 服务列表，在其中连接一个服务。
    Providers,
}

/// 收录草稿弹窗编辑的内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftEditorTarget {
    /// 已保存的草稿。
    Edit { id: String, intro: DraftEditorIntro },
    /// 以已有条目为底新建一条。
    Duplicate { id: String },
    /// 从空白表单新建，可带上已经识别出的仓库。
    Blank { owner: String, repo: String },
}

/// 打开收录草稿弹窗时先说明的情况。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DraftEditorIntro {
    #[default]
    None,
    /// 直接收录时没有通过校验，标出有问题的字段。
    FixErrors,
    /// 刚按仓库地址建好；列表没能刷新时附上原因。
    Created { warning: Option<String> },
}

/// 弹窗指令（由 `ModalHost` 消费）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenModal {
    AppDetail {
        app_id: String,
        force_refresh: bool,
    },
    DeveloperProfile {
        login: String,
    },
    AppImport,
    /// 新建或编辑收录草稿。
    DraftEditor(DraftEditorTarget),
    /// 按仓库地址新建收录草稿。
    DraftRepo,
    /// 填写已提交的 Issue 链接。
    IssueLink {
        app_id: String,
    },
    InstallLocation {
        app_id: String,
        asset: yezi_core::models::InstallLocationAsset,
        /// 用户手动点选的安装包，未点选时为 `None`
        selected_asset: Option<String>,
        release_target: Option<yezi_core::models::SharedReleaseTarget>,
    },
    ToolOptions {
        app_id: String,
        name: String,
    },
    CatalogPlugins(String),
    CatalogDetail {
        parent: gpui::WeakEntity<crate::views::plugins::PluginPanel>,
        request: String,
    },
    /// 从应用正文打开的插件设置，关闭后回到原文。
    PluginSetup(PluginSetup),
    /// 确认插件页选中的安装包或更新。
    PluginReview(gpui::WeakEntity<crate::views::plugins::PluginPanel>),
    RulesManager,
    LaunchpadDiscussion {
        source: gpui::WeakEntity<crate::views::launchpad::LaunchpadView>,
        discussion_repo: String,
        discussion_number: u64,
        app_id: Option<String>,
    },
    LaunchpadSubmit,
    ShareBadge {
        app_id: String,
    },
    CollectionPreview {
        title: Option<String>,
        note: Option<String>,
        app_ids: Vec<String>,
    },
    CollectionShare {
        app_ids: Vec<String>,
    },
    InstallConfirm(InstallConfirmRequest),
}

/// 全局导航、聚焦参数、每视图滚动记忆与弹窗指令栈。
#[derive(Debug, Clone, Default)]
pub struct NavigationStore {
    /// 使依赖当前页面和弹窗的异步回执在导航后失效。
    pub version: u64,
    pub current_view: ViewType,
    pub view_focus: Option<ViewFocus>,
    pub category_focus: Option<String>,
    pub launchpad_focus_id: Option<String>,
    pub scroll_offsets: HashMap<ViewType, f32>,
    pub modal_stack: Vec<OpenModal>,
}

impl NavigationStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// 切换至合法视图；离开 `Categories` 自动清除分类聚焦；返回视图是否发生变化。
    pub fn navigate(&mut self, view: ViewType) -> bool {
        self.version += 1;
        self.consume_launchpad_focus();
        if self.current_view == view {
            return false;
        }
        if self.current_view == ViewType::Categories && view != ViewType::Categories {
            self.category_focus = None;
        }
        self.current_view = view;
        true
    }

    /// 按字符串导航（兼容深链别名 `updates`）；未知视图名被拒绝并保持原状，返回是否合法并处理。
    pub fn navigate_str(&mut self, raw: &str) -> bool {
        let Some(target) = resolve_view_target(raw) else {
            return false;
        };
        let _ = self.navigate(target.view);
        if let Some(focus) = target.focus {
            self.view_focus = Some(focus);
        }
        true
    }

    pub fn open_category(&mut self, category: impl Into<String>) {
        self.category_focus = Some(category.into());
        let _ = self.navigate(ViewType::Categories);
    }

    pub fn open_launchpad_item(&mut self, app_id: impl Into<String>) {
        let _ = self.navigate(ViewType::Launchpad);
        self.launchpad_focus_id = Some(app_id.into());
        self.view_focus = Some(ViewFocus::LaunchpadItem);
    }

    pub fn consume_view_focus(&mut self) -> Option<ViewFocus> {
        self.view_focus.take()
    }

    pub fn consume_launchpad_focus(&mut self) -> Option<String> {
        if self.view_focus == Some(ViewFocus::LaunchpadItem) {
            self.view_focus = None;
        }
        self.launchpad_focus_id.take()
    }

    pub fn save_scroll_offset(&mut self, view: ViewType, offset: f32) {
        let clamped = if offset.is_finite() && offset > 0.0 {
            offset
        } else {
            0.0
        };
        self.scroll_offsets.insert(view, clamped);
    }

    /// 读取指定视图的滚动位置；`home` 处于临时搜索态时不恢复记忆，统一回到顶部 `0.0`。
    pub fn scroll_offset(&self, view: ViewType, is_home_searching: bool) -> f32 {
        if view == ViewType::Home && is_home_searching {
            return 0.0;
        }
        self.scroll_offsets.get(&view).copied().unwrap_or(0.0)
    }

    pub fn push_modal(&mut self, modal: OpenModal) {
        if matches!(
            modal,
            OpenModal::AppDetail { .. }
                | OpenModal::InstallConfirm(_)
                | OpenModal::DeveloperProfile { .. }
                | OpenModal::CollectionPreview { .. }
                | OpenModal::LaunchpadDiscussion { .. }
        ) {
            self.consume_launchpad_focus();
        }
        self.version += 1;
        self.modal_stack.push(modal);
    }

    pub fn replace_or_open_detail(&mut self, app_id: String, force_refresh: bool) {
        if matches!(self.top_modal(), Some(OpenModal::AppDetail { .. })) {
            self.modal_stack.pop();
        }
        self.push_modal(OpenModal::AppDetail {
            app_id,
            force_refresh,
        });
    }

    pub fn remove_modal(&mut self, modal: &OpenModal) -> bool {
        let Some(ix) = self.modal_stack.iter().rposition(|entry| entry == modal) else {
            return false;
        };
        let mut index = 0;
        self.retain_modals(|_| {
            let keep = index != ix;
            index += 1;
            keep
        });
        true
    }

    pub fn retain_modals(&mut self, mut keep: impl FnMut(&OpenModal) -> bool) {
        let count = self.modal_stack.len();
        // A catalog flow is pushed directly above its source. Removing that source
        // must discard both dependent layers while keeping unrelated overlays.
        let mut removed_parent = false;
        self.modal_stack.retain(|modal| {
            let dependent = matches!(
                modal,
                OpenModal::CatalogPlugins(_)
                    | OpenModal::CatalogDetail { .. }
                    | OpenModal::PluginSetup(_)
            );
            let retain = keep(modal) && !(removed_parent && dependent);
            removed_parent = !retain
                && matches!(
                    modal,
                    OpenModal::AppDetail { .. } | OpenModal::CatalogPlugins(_)
                );
            retain
        });
        if self.modal_stack.len() != count {
            self.version += 1;
        }
    }

    pub fn close_top_modal(&mut self) -> Option<OpenModal> {
        let closed = self.modal_stack.pop()?;
        self.version += 1;
        Some(closed)
    }

    pub fn close_all_modals(&mut self) {
        self.retain_modals(|_| false);
    }

    pub fn top_modal(&self) -> Option<&OpenModal> {
        self.modal_stack.last()
    }

    pub fn has_open_modal(&self) -> bool {
        !self.modal_stack.is_empty()
    }
}

#[test]
fn modal_revisions_track_replacements_removals_and_reopening() {
    let mut nav = NavigationStore::new();
    nav.push_modal(OpenModal::LaunchpadSubmit);
    nav.replace_or_open_detail("o/a".into(), false);
    let before = nav.version;
    nav.open_launchpad_item("o/old");
    assert!(!nav.navigate_str("unknown"));
    assert!(nav.launchpad_focus_id.is_some());
    nav.replace_or_open_detail("o/b".into(), false);
    assert!(nav.launchpad_focus_id.is_none());
    assert_eq!(nav.version, before + 2);
    assert_eq!(nav.modal_stack.len(), 2);
    assert!(nav.remove_modal(&OpenModal::LaunchpadSubmit));
    assert_eq!(nav.version, before + 3);
    nav.retain_modals(|_| true);
    assert_eq!(nav.version, before + 3);
    nav.close_all_modals();
    nav.push_modal(OpenModal::LaunchpadSubmit);
    nav.close_top_modal();
    nav.push_modal(OpenModal::LaunchpadSubmit);
    assert_eq!(nav.version, before + 7);
}

#[test]
fn catalog_parent_removal_discards_only_its_dependent_dialogs() {
    for through_filter in [false, true] {
        let mut nav = NavigationStore::new();
        let source = OpenModal::AppDetail {
            app_id: "a/one".into(),
            force_refresh: false,
        };
        nav.push_modal(OpenModal::LaunchpadSubmit);
        nav.push_modal(source.clone());
        nav.push_modal(OpenModal::CatalogPlugins("a/one".into()));
        nav.push_modal(OpenModal::CatalogDetail {
            parent: gpui::WeakEntity::new_invalid(),
            request: "receipt".into(),
        });
        nav.push_modal(OpenModal::AppImport);
        if through_filter {
            nav.retain_modals(|m| !matches!(m, OpenModal::AppDetail { .. }));
        } else {
            assert!(nav.remove_modal(&source));
        }
        assert_eq!(
            nav.modal_stack,
            vec![OpenModal::LaunchpadSubmit, OpenModal::AppImport]
        );
    }
}
