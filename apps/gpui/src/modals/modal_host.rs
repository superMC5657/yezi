//! 统一分层弹窗托管壳（`ModalHost` / `ModalStack`）：
//! 维护 `Vec<ModalEntry>` 分层堆栈、半透遮罩点击关闭、`Esc` 逐层关闭与键盘焦点陷阱。

use crate::components::layout;
use crate::modals::app_detail::AppDetailModal;
use crate::modals::app_import::AppImportModal;
use crate::modals::collection_preview::CollectionPreviewModal;
use crate::modals::collection_share::CollectionShareModal;
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::modals::install_confirm::InstallConfirmDialog;
use crate::modals::install_location::InstallLocationDialog;
use crate::modals::launchpad_discussion::LaunchpadDiscussionModal;
use crate::modals::launchpad_submit::LaunchpadSubmitModal;
use crate::modals::modal_shell::ModalLayer;
use crate::modals::rules_manager::RulesManagerModal;
use crate::modals::share_badge::ShareBadgeModal;
use crate::modals::tool_options::ToolOptionsDialog;
use crate::stores::{AppStore, OpenModal};
use crate::theme::motion::{EnterExt as _, ENTER_LAYER};
use crate::theme::YeziTheme;
use crate::views::pending::draft_dialog::PendingDraftDialog;
use crate::views::pending::issue_dialog::PendingIssueDialog;
use crate::views::pending::repo_dialog::PendingRepoDialog;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    actions, div, px, AnyElement, App, AppContext as _, Context, Entity, FocusHandle,
    Focusable as _, Global, InteractiveElement as _, IntoElement, KeyBinding, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription,
    WeakFocusHandle, Window,
};
use gpui_component::input::Escape as InputEscape;

actions!(yezi_modal, [ModalEscape, ModalFocusNext, ModalFocusPrev]);

/// 跳过背景里的控件，把焦点移到弹窗内的下一个控件。弹窗内没有可聚焦的控件时，
/// 绕窗口一圈后把焦点放回弹窗本身。
pub(crate) fn cycle_modal_focus(
    root: &FocusHandle,
    forward: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let mut first = None;
    loop {
        if forward {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        if root.contains_focused(window, cx) && !root.is_focused(window) {
            return;
        }
        let here = window.focused(cx);
        if here.is_none() || here == first {
            break;
        }
        first = first.or(here);
    }
    window.focus(root, cx);
}

#[derive(Default)]
struct ModalKeybindingsInitialized;
impl Global for ModalKeybindingsInitialized {}

/// 幂等注册弹窗宿主快捷键（`Escape` 关闭栈顶可关闭弹窗）。
pub fn init_keybindings(cx: &mut App) {
    if cx.has_global::<ModalKeybindingsInitialized>() {
        return;
    }
    cx.set_global(ModalKeybindingsInitialized);
    cx.bind_keys([
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            gpui_component::input::Copy,
            Some("YeziInstallerDiagnostic"),
        ),
        KeyBinding::new("escape", ModalEscape, Some("YeziModal")),
        KeyBinding::new("tab", ModalFocusNext, Some("YeziModal")),
        KeyBinding::new("shift-tab", ModalFocusPrev, Some("YeziModal")),
    ]);
}

/// 弹窗种类标识。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModalKind {
    AppDetail,
    DeveloperProfile,
    AppImport,
    DraftEditor,
    DraftRepo,
    IssueLink,
    InstallLocation,
    ToolOptions,
    Plugins,
    RulesManager,
    LaunchpadDiscussion,
    LaunchpadSubmit,
    ShareBadge,
    CollectionPreview,
    CollectionShare,
    InstallConfirm,
}

impl ModalKind {
    pub fn from_open_modal(modal: &OpenModal) -> Self {
        match modal {
            OpenModal::AppDetail { .. } => Self::AppDetail,
            OpenModal::DeveloperProfile { .. } => Self::DeveloperProfile,
            OpenModal::ToolOptions { .. } => Self::ToolOptions,
            OpenModal::InstallLocation { .. } => Self::InstallLocation,
            OpenModal::AppImport => Self::AppImport,
            OpenModal::DraftEditor(_) => Self::DraftEditor,
            OpenModal::DraftRepo => Self::DraftRepo,
            OpenModal::IssueLink { .. } => Self::IssueLink,
            OpenModal::PluginSetup(_)
            | OpenModal::CatalogPlugins(_)
            | OpenModal::CatalogDetail { .. }
            | OpenModal::PluginReview(_) => Self::Plugins,
            OpenModal::RulesManager => Self::RulesManager,
            OpenModal::LaunchpadDiscussion { .. } => Self::LaunchpadDiscussion,
            OpenModal::LaunchpadSubmit => Self::LaunchpadSubmit,
            OpenModal::ShareBadge { .. } => Self::ShareBadge,
            OpenModal::CollectionPreview { .. } => Self::CollectionPreview,
            OpenModal::CollectionShare { .. } => Self::CollectionShare,
            OpenModal::InstallConfirm(_) => Self::InstallConfirm,
        }
    }

    pub const fn default_layer(self) -> ModalLayer {
        match self {
            Self::LaunchpadDiscussion => ModalLayer::Sub,
            Self::InstallConfirm | Self::ToolOptions | Self::InstallLocation => ModalLayer::Confirm,
            Self::AppImport | Self::RulesManager | Self::Plugins => ModalLayer::Top,
            _ => ModalLayer::Base,
        }
    }

    pub const fn is_blocking(self) -> bool {
        false
    }
}

/// 弹窗实例句柄（按栈条目持久化，避免上层压栈或重渲染重建底层状态）。
pub enum ModalViewInstance {
    AppDetail(Entity<AppDetailModal>),
    AppImport(Entity<AppImportModal>),
    DraftEditor(Entity<PendingDraftDialog>),
    DraftRepo(Entity<PendingRepoDialog>),
    IssueLink(Entity<PendingIssueDialog>),
    InstallLocation(Entity<InstallLocationDialog>),
    ToolOptions(Entity<ToolOptionsDialog>),
    CollectionPreview(Entity<CollectionPreviewModal>),
    CollectionShare(Entity<CollectionShareModal>),
    DeveloperProfile(Entity<DeveloperProfileModal>),
    InstallConfirm(Entity<InstallConfirmDialog>),
    LaunchpadDiscussion(Entity<LaunchpadDiscussionModal>),
    LaunchpadSubmit(Entity<LaunchpadSubmitModal>),
    Plugins(Entity<crate::views::plugins::PluginPanel>),
    CatalogDetail(Entity<crate::views::plugins::CatalogDetail>),
    PluginReview(Entity<crate::views::plugins::PluginReview>),
    RulesManager(Entity<RulesManagerModal>),
    ShareBadge(Entity<ShareBadgeModal>),
}

impl ModalViewInstance {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::AppDetail(entity) => entity.read(cx).focus_handle(cx),
            Self::AppImport(entity) => entity.read(cx).focus_handle(cx),
            Self::DraftEditor(entity) => entity.read(cx).focus_handle(cx),
            Self::DraftRepo(entity) => entity.read(cx).focus_handle(cx),
            Self::IssueLink(entity) => entity.read(cx).focus_handle(cx),
            Self::InstallLocation(entity) => entity.read(cx).focus_handle(cx),
            Self::ToolOptions(entity) => entity.read(cx).focus_handle(cx),
            Self::CollectionPreview(entity) => entity.read(cx).focus_handle(cx),
            Self::CollectionShare(entity) => entity.read(cx).focus_handle(cx),
            Self::DeveloperProfile(entity) => entity.read(cx).focus_handle(cx),
            Self::InstallConfirm(entity) => entity.read(cx).focus_handle(cx),
            Self::LaunchpadDiscussion(entity) => entity.read(cx).focus_handle(cx),
            Self::LaunchpadSubmit(entity) => entity.read(cx).focus_handle(cx),
            Self::CatalogDetail(entity) => entity.read(cx).focus_handle(cx),
            Self::PluginReview(entity) => entity.read(cx).focus_handle(cx),
            Self::Plugins(entity) => entity.read(cx).focus_handle(cx),
            Self::RulesManager(entity) => entity.read(cx).focus_handle(cx),
            Self::ShareBadge(entity) => entity.read(cx).focus_handle(cx),
        }
    }

    fn render_element(
        &self,
        _is_top: bool,
        _app_store: &Entity<AppStore>,
        _cx: &App,
    ) -> AnyElement {
        match self {
            Self::AppDetail(entity) => entity.clone().into_any_element(),
            Self::AppImport(entity) => entity.clone().into_any_element(),
            Self::DraftEditor(entity) => entity.clone().into_any_element(),
            Self::DraftRepo(entity) => entity.clone().into_any_element(),
            Self::IssueLink(entity) => entity.clone().into_any_element(),
            Self::InstallLocation(entity) => entity.clone().into_any_element(),
            Self::ToolOptions(entity) => entity.clone().into_any_element(),
            Self::CollectionPreview(entity) => entity.clone().into_any_element(),
            Self::CollectionShare(entity) => entity.clone().into_any_element(),
            Self::DeveloperProfile(entity) => entity.clone().into_any_element(),
            Self::InstallConfirm(entity) => entity.clone().into_any_element(),
            Self::LaunchpadDiscussion(entity) => entity.clone().into_any_element(),
            Self::LaunchpadSubmit(entity) => entity.clone().into_any_element(),
            Self::CatalogDetail(entity) => entity.clone().into_any_element(),
            Self::PluginReview(entity) => entity.clone().into_any_element(),
            Self::Plugins(entity) => entity.clone().into_any_element(),
            Self::RulesManager(entity) => entity.clone().into_any_element(),
            Self::ShareBadge(entity) => entity.clone().into_any_element(),
        }
    }
}

/// 弹窗堆栈中的单层条目。
pub struct ModalEntry {
    pub spec: OpenModal,
    pub kind: ModalKind,
    pub layer: ModalLayer,
    pub is_blocking: bool,
    pub close_on_backdrop: bool,
    pub close_on_escape: bool,
    pub view: ModalViewInstance,
    // 被子弹窗遮住前的焦点。仅在该层重新成为栈顶时消费，不延长控件寿命。
    resume_focus: Option<WeakFocusHandle>,
}

impl ModalEntry {
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.focus_handle(cx)
    }
}

/// 纯弹窗堆栈模型：管理多层压栈、门禁阻塞判定与 `Esc`/遮罩关闭权限。
#[derive(Default)]
pub struct ModalStack {
    entries: Vec<ModalEntry>,
}

impl ModalStack {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[ModalEntry] {
        &self.entries
    }

    pub fn top(&self) -> Option<&ModalEntry> {
        self.entries.last()
    }

    pub fn can_close_top_on_escape(&self) -> bool {
        self.entries
            .last()
            .is_some_and(|e| !e.is_blocking && e.close_on_escape)
    }

    pub fn can_close_top_on_backdrop(&self) -> bool {
        self.entries
            .last()
            .is_some_and(|e| !e.is_blocking && e.close_on_backdrop)
    }

    /// 根据 `AppStore` 的 `modal_stack` 增量对齐实体实例，保留已存在底层弹窗的状态。
    pub fn sync_with(
        &mut self,
        desired: &[OpenModal],
        app_store: &Entity<AppStore>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        if self.entries.len() == desired.len()
            && self
                .entries
                .iter()
                .zip(desired.iter())
                .all(|(entry, spec)| &entry.spec == spec)
        {
            return false;
        }

        // 相同 spec 可以重复入栈，是否换层按复用的条目判断，而非只比较参数。
        let mut top_changed = true;
        let focused = window.focused(cx);
        let mut old_slots: Vec<Option<ModalEntry>> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(Some)
            .collect();
        let mut next_entries = Vec::with_capacity(desired.len());

        for (ix, spec) in desired.iter().enumerate() {
            if let Some(pos) = old_slots
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|e| &e.spec == spec))
            {
                if let Some(mut existing) = old_slots[pos].take() {
                    if pos + 1 == old_slots.len() {
                        top_changed = ix + 1 != desired.len();
                        if top_changed {
                            existing.resume_focus = focused.as_ref().map(FocusHandle::downgrade);
                        }
                    }
                    next_entries.push(existing);
                }
            } else if let Some(reused) =
                take_reusable_app_detail(&mut old_slots, next_entries.len(), spec, cx)
            {
                next_entries.push(reused);
            } else {
                next_entries.push(build_modal_entry(spec.clone(), app_store, window, cx));
            }
        }

        for entry in old_slots.into_iter().flatten() {
            match entry.view {
                ModalViewInstance::AppDetail(view) => view.update(cx, |view, _| view.close_reads()),
                ModalViewInstance::DeveloperProfile(view) => {
                    view.update(cx, |view, _| view.close_reads())
                }
                ModalViewInstance::LaunchpadDiscussion(view) => {
                    // A pending write may cause two equal specs to share a
                    // controller. Only remove the last visible subscription.
                    if !next_entries.iter().any(|entry| {
                        matches!(
                            &entry.view, ModalViewInstance::LaunchpadDiscussion(other)
                                if other.entity_id() == view.entity_id()
                        )
                    }) {
                        view.update(cx, |view, _| view.close_reads());
                    }
                }
                _ => {}
            }
        }
        self.entries = next_entries;
        top_changed
    }
}

/// 同一层级的 `AppDetail` 仅换了目标应用时复用原实体原地切换，避免整弹窗重建与重复请求。
fn take_reusable_app_detail(
    old_slots: &mut [Option<ModalEntry>],
    index: usize,
    spec: &OpenModal,
    cx: &mut App,
) -> Option<ModalEntry> {
    let OpenModal::AppDetail {
        app_id,
        force_refresh,
    } = spec
    else {
        return None;
    };
    let slot = old_slots.get_mut(index)?;
    if !matches!(
        slot.as_ref().map(|e| &e.view),
        Some(ModalViewInstance::AppDetail(_))
    ) {
        return None;
    }
    let mut entry = slot.take()?;
    if let ModalViewInstance::AppDetail(entity) = &entry.view {
        if entity.read(cx).current_app_id() != app_id {
            let (next, force) = (app_id.clone(), *force_refresh);
            entity.update(cx, |m, cx| m.reset_for_app(next, force, cx));
        }
    }
    entry.spec = spec.clone();
    entry.resume_focus = None;
    Some(entry)
}

fn build_modal_entry(
    spec: OpenModal,
    app_store: &Entity<AppStore>,
    window: &mut Window,
    cx: &mut App,
) -> ModalEntry {
    let kind = ModalKind::from_open_modal(&spec);
    let layer = kind.default_layer();
    let is_blocking = kind.is_blocking();

    let view = match &spec {
        OpenModal::AppDetail {
            app_id,
            force_refresh,
        } => {
            let store = app_store.clone();
            let id = app_id.clone();
            let force = *force_refresh;
            let entity = cx.new(|cx| AppDetailModal::new(store, id, force, cx));
            ModalViewInstance::AppDetail(entity)
        }
        OpenModal::InstallLocation {
            app_id,
            asset,
            selected_asset,
            release_target,
        } => ModalViewInstance::InstallLocation(cx.new(|cx| {
            InstallLocationDialog::new(
                app_store.clone(),
                app_id.clone(),
                asset.clone(),
                selected_asset.clone(),
                release_target.clone(),
                cx,
            )
        })),
        OpenModal::ToolOptions { app_id, name } => ModalViewInstance::ToolOptions(cx.new(|cx| {
            ToolOptionsDialog::new(app_store.clone(), app_id.clone(), name.clone(), window, cx)
        })),
        OpenModal::AppImport => {
            let store = app_store.clone();
            let entity = cx.new(|cx| AppImportModal::new(store, cx));
            ModalViewInstance::AppImport(entity)
        }
        OpenModal::DraftEditor(target) => ModalViewInstance::DraftEditor(
            cx.new(|cx| PendingDraftDialog::new(app_store.clone(), target.clone(), window, cx)),
        ),
        OpenModal::DraftRepo => ModalViewInstance::DraftRepo(
            cx.new(|cx| PendingRepoDialog::new(app_store.clone(), window, cx)),
        ),
        OpenModal::IssueLink { app_id } => ModalViewInstance::IssueLink(
            cx.new(|cx| PendingIssueDialog::new(app_store.clone(), app_id.clone(), window, cx)),
        ),
        OpenModal::DeveloperProfile { login } => {
            let store = app_store.clone();
            let dev_login = login.clone();
            let entity = cx.new(|cx| DeveloperProfileModal::new(store, dev_login, window, cx));
            ModalViewInstance::DeveloperProfile(entity)
        }
        OpenModal::CatalogDetail { parent, request } => {
            ModalViewInstance::CatalogDetail(cx.new(|cx| {
                crate::views::plugins::CatalogDetail::new(
                    parent.clone(),
                    request.clone(),
                    app_store.clone(),
                    cx,
                )
            }))
        }
        OpenModal::CatalogPlugins(current) => ModalViewInstance::Plugins(cx.new(|cx| {
            crate::views::plugins::PluginPanel::catalog(app_store.clone(), current.clone(), cx)
        })),
        OpenModal::PluginReview(parent) => ModalViewInstance::PluginReview(
            cx.new(|cx| crate::views::plugins::PluginReview::new(parent.clone(), cx)),
        ),
        OpenModal::PluginSetup(setup) => ModalViewInstance::Plugins(cx.new(|cx| {
            crate::views::plugins::PluginPanel::setup(app_store.clone(), setup.clone(), cx)
        })),
        OpenModal::RulesManager => {
            let store = app_store.clone();
            let entity = cx.new(|cx| RulesManagerModal::new(store, window, cx));
            ModalViewInstance::RulesManager(entity)
        }
        OpenModal::LaunchpadDiscussion {
            source,
            discussion_repo,
            discussion_number,
            app_id,
        } => {
            let store = app_store.clone();
            let repo = discussion_repo.clone();
            let num = *discussion_number;
            let aid = app_id.clone();
            let pending = source
                .upgrade()
                .and_then(|view| view.read(cx).writing_discussion(&repo, num, aid.as_deref()));
            let entity = pending.unwrap_or_else(|| {
                cx.new(|cx| {
                    LaunchpadDiscussionModal::new(store, source.clone(), repo, num, aid, window, cx)
                })
            });
            entity.update(cx, |dialog, _| dialog.reopen_reads());
            ModalViewInstance::LaunchpadDiscussion(entity)
        }
        OpenModal::LaunchpadSubmit => {
            let store = app_store.clone();
            let entity = cx.new(|cx| LaunchpadSubmitModal::new(store, window, cx));
            ModalViewInstance::LaunchpadSubmit(entity)
        }
        OpenModal::ShareBadge { app_id } => {
            let store = app_store.clone();
            let id = app_id.clone();
            let entity = cx.new(|cx| ShareBadgeModal::new(store, id, cx));
            ModalViewInstance::ShareBadge(entity)
        }
        OpenModal::CollectionPreview {
            title,
            note,
            app_ids,
        } => {
            let store = app_store.clone();
            let t = title.clone();
            let n = note.clone();
            let ids = app_ids.clone();
            let entity = cx.new(|cx| CollectionPreviewModal::new(store, t, n, ids, cx));
            ModalViewInstance::CollectionPreview(entity)
        }
        OpenModal::CollectionShare { app_ids } => {
            let store = app_store.clone();
            let ids = app_ids.clone();
            let entity = cx.new(|cx| CollectionShareModal::new(store, ids, window, cx));
            ModalViewInstance::CollectionShare(entity)
        }
        OpenModal::InstallConfirm(request) => {
            let store = app_store.clone();
            let req = request.clone();
            let entity = cx.new(|cx| InstallConfirmDialog::new(store, req, window, cx));
            ModalViewInstance::InstallConfirm(entity)
        }
    };

    ModalEntry {
        spec,
        kind,
        layer,
        is_blocking,
        close_on_backdrop: !is_blocking,
        close_on_escape: !is_blocking,
        view,
        resume_focus: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum BackdropPressOrigin {
    #[default]
    None,
    Content,
    Backdrop,
}

/// 统一弹窗宿主视图：挂载于 `MainShellView` 主内容上方、`ToastLayer` 下方。
pub struct ModalHost {
    app_store: Entity<AppStore>,
    stack: ModalStack,
    previous_focus: Option<WeakFocusHandle>,
    backdrop_press_origin: BackdropPressOrigin,
    _subscription: Subscription,
}

impl ModalHost {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        init_keybindings(cx);
        let subscription = cx.observe_in(&app_store, window, |this, _, window, cx| {
            let desired = &this.app_store.read(cx).navigation.modal_stack;
            if this
                .stack
                .entries()
                .iter()
                .map(|entry| &entry.spec)
                .eq(desired)
            {
                return;
            }
            crate::frame_trace::count("observe.modal");
            this.sync_stack(window, cx);
            cx.notify();
        });
        let mut host = Self {
            app_store,
            stack: ModalStack::new(),
            previous_focus: None,
            backdrop_press_origin: BackdropPressOrigin::None,
            _subscription: subscription,
        };
        host.sync_stack(window, cx);
        host
    }

    pub fn stack(&self) -> &ModalStack {
        &self.stack
    }

    pub fn is_open(&self) -> bool {
        !self.stack.is_empty()
    }

    pub fn sync_stack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::frame_trace::count("derive.modal_stack");
        let desired = self.app_store.read(cx).navigation.modal_stack.clone();
        if self.stack.is_empty() && !desired.is_empty() {
            self.previous_focus = window.focused(cx).map(|focus| focus.downgrade());
        }
        if !self.stack.sync_with(&desired, &self.app_store, window, cx) {
            return;
        }

        self.backdrop_press_origin = BackdropPressOrigin::None;
        if let Some(top) = self.stack.entries.last_mut() {
            let root = top.focus_handle(cx);
            // 仅恢复仍在父层渲染树内的控件；已卸载或换层时回到弹窗根。
            let target = top
                .resume_focus
                .take()
                .and_then(|focus| focus.upgrade())
                .filter(|focus| root.contains(focus, window))
                .unwrap_or(root);
            window.focus(&target, cx);
        } else if let Some(prev) = self.previous_focus.take().and_then(|focus| focus.upgrade()) {
            if prev.is_rendered(window) {
                window.focus(&prev, cx);
            }
        }
    }

    fn is_top_dynamically_blocked(&self, cx: &App) -> bool {
        let Some(top) = self.stack.top() else {
            return false;
        };
        match &top.view {
            ModalViewInstance::ToolOptions(e) => e.read(cx).busy,
            ModalViewInstance::PluginReview(e) => e.read(cx).committing(cx),
            ModalViewInstance::AppImport(e) => e.read(cx).is_importing(),
            ModalViewInstance::DraftEditor(e) => e.read(cx).is_writing(),
            ModalViewInstance::IssueLink(e) => e.read(cx).is_writing(),
            ModalViewInstance::CollectionPreview(e) => e.read(cx).is_batch_installing(),
            _ => false,
        }
    }

    fn dismiss_top(&mut self, escape: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_top_dynamically_blocked(cx) {
            return;
        }
        if let Some(ModalViewInstance::AppDetail(detail)) = self.stack.top().map(|e| &e.view) {
            if detail.update(cx, |detail, cx| detail.dismiss_readme_layer(cx)) {
                return;
            }
        }
        match self.stack.top().map(|e| &e.view) {
            Some(ModalViewInstance::CatalogDetail(detail)) => {
                detail.update(cx, |detail, cx| detail.back(cx));
            }
            Some(ModalViewInstance::Plugins(dialog)) if dialog.read(cx).in_catalog() => {
                dialog.update(cx, |dialog, cx| dialog.back_in_catalog(escape, cx));
            }
            // 点遮罩离开时保存还在输入的设置，Esc 则放弃。
            Some(ModalViewInstance::Plugins(dialog)) if !escape => {
                dialog.update(cx, |dialog, cx| dialog.close(cx));
            }
            // Esc 和遮罩与「取消」一致，避免遗留等待校验的下载任务。
            Some(ModalViewInstance::InstallConfirm(dialog)) => {
                dialog.update(cx, |dialog, cx| dialog.trigger_cancel(window, cx));
            }
            // 有未保存的修改时由弹窗先提醒一次。
            Some(ModalViewInstance::DraftEditor(dialog)) => {
                dialog.update(cx, |dialog, cx| dialog.request_close(cx));
            }
            _ => {
                self.app_store.update(cx, |store, cx| {
                    store.close_top_modal(cx);
                });
            }
        }
    }

    /// `Tab` / `Shift+Tab` 焦点陷阱：沿窗口 tab 序列前进/后退，跳过栈顶弹窗以外的焦点；
    /// 若遍历上限内找不到弹窗内的 tab stop，则回落到弹窗根焦点。
    fn cycle_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.stack.top().map(|top| top.focus_handle(cx)) else {
            return;
        };
        cycle_modal_focus(&root, forward, window, cx);
    }

    fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stack.can_close_top_on_escape() {
            self.dismiss_top(true, window, cx);
        }
    }

    fn handle_backdrop_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pressed_backdrop =
            std::mem::take(&mut self.backdrop_press_origin) == BackdropPressOrigin::Backdrop;
        if pressed_backdrop && self.stack.can_close_top_on_backdrop() {
            self.dismiss_top(false, window, cx);
        }
    }
}

impl Render for ModalHost {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frame_trace::count("render.modal");
        if self.stack.is_empty() {
            return div().into_any_element();
        }

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let margin = theme.space(layout().modal_margin);
        let last_idx = self.stack.len().saturating_sub(1);

        // 从广场讨论进入详情时，详情接替讨论成为可见首层。原讨论仅保留
        // 布局和焦点树，返回时无需重新请求数据或重建输入框、滚动位置。
        let entries = self.stack.entries();
        let visible_root = if entries[0].kind == ModalKind::LaunchpadDiscussion {
            entries
                .iter()
                .position(|e| e.kind == ModalKind::AppDetail)
                .unwrap_or(0)
        } else {
            0
        };
        let mut layers: Vec<AnyElement> = Vec::with_capacity(self.stack.len());
        for (ix, entry) in self.stack.entries().iter().enumerate() {
            let is_top = ix == last_idx;
            let backdrop_bg = if ix == visible_root {
                palette.overlay_bg
            } else {
                palette.overlay_bg.alpha(0.32)
            };
            let content = entry.view.render_element(is_top, &self.app_store, cx);

            let layer_el = if is_top {
                div()
                    .id(("yezi-modal-layer", ix))
                    // 最前层独占命中；子滚动区优先处理，触底后的余量止于本层。
                    .occlude()
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .on_mouse_down(
                        MouseButton::Navigate(gpui::NavigationDirection::Back),
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.handle_escape(window, cx);
                        }),
                    )
                    .on_back_gesture(cx.listener(
                        |this, event: &gpui::BackGestureEvent, window, cx| {
                            if event.phase == gpui::BackGesturePhase::Committed {
                                this.handle_escape(window, cx);
                            }
                        },
                    ))
                    .key_context("YeziModal")
                    .on_action(cx.listener(|this, _: &ModalEscape, window, cx| {
                        this.handle_escape(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &InputEscape, window, cx| {
                        this.handle_escape(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &ModalFocusNext, window, cx| {
                        this.cycle_focus(true, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &ModalFocusPrev, window, cx| {
                        this.cycle_focus(false, window, cx);
                    }))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(margin)
                    // 每次左键按下在捕获阶段重置按下落点；内容区（后绘，先冒泡）记录为 Content，
                    // 遮罩（先绘，后冒泡）仅在仍为 None 时记录为 Backdrop，全程不吞掉 MouseDown 冒泡，
                    // 从而同时保住侧键返回、遮罩防误关与窗口级文本划选。
                    .capture_any_mouse_down(cx.listener(|this, ev: &gpui::MouseDownEvent, _, _| {
                        if ev.button == MouseButton::Left {
                            this.backdrop_press_origin = BackdropPressOrigin::None;
                        }
                    }))
                    .child(
                        div()
                            .id(("yezi-modal-backdrop", ix))
                            .absolute()
                            .inset_0()
                            .bg(backdrop_bg)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    if this.backdrop_press_origin == BackdropPressOrigin::None {
                                        this.backdrop_press_origin = BackdropPressOrigin::Backdrop;
                                    }
                                }),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.handle_backdrop_click(window, cx);
                            }))
                            .fade_in("yezi-modal-backdrop-enter", ENTER_LAYER),
                    )
                    .child(
                        div()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| {
                                    this.backdrop_press_origin = BackdropPressOrigin::Content;
                                }),
                            )
                            .child(content)
                            .slide_in("yezi-modal-enter", ENTER_LAYER, px(8.0)),
                    )
                    .into_any_element()
            } else {
                div()
                    .id(("yezi-modal-layer", ix))
                    // 仅显示首层和当前层；历史层保留布局以恢复控件焦点与滚动位置。
                    .when(ix != visible_root, |layer| layer.invisible())
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(margin)
                    // 与最前层同名的进场动画：层级变化时沿用已播完的状态，返回时不会重播。
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .bg(backdrop_bg)
                            .fade_in("yezi-modal-backdrop-enter", ENTER_LAYER),
                    )
                    .child(
                        div()
                            .child(content)
                            .slide_in("yezi-modal-enter", ENTER_LAYER, px(8.0)),
                    )
                    .into_any_element()
            };
            layers.push(layer_el);
        }

        div()
            .id("yezi-modal-host")
            .size_full()
            // 遮罩挡住背景视图的滚轮/悬停；弹窗内部滚动体先于此处消费滚轮事件
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .children(layers)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;
    use crate::theme;
    use gpui::{
        point, size, Entity, EntityId, KeyUpEvent, Keystroke, Modifiers, TestAppContext,
        VisualTestContext,
    };
    use gpui_component::Root;

    fn app_detail_entity(host: &ModalHost) -> Entity<AppDetailModal> {
        match &host.stack().top().expect("top modal").view {
            ModalViewInstance::AppDetail(e) => e.clone(),
            _ => panic!("top modal is not AppDetail"),
        }
    }

    fn modal_window(
        cx: &mut TestAppContext,
    ) -> (Entity<AppStore>, Entity<ModalHost>, VisualTestContext) {
        let store = cx.update(|cx| {
            gpui_component::init(cx);
            Locale::init(cx, Locale::EnUs);
            theme::init(cx);
            AppStore::init(cx)
        });
        let mut host_entity = None;
        let st = store.clone();
        let handle = cx.open_window(gpui::DEFAULT_WINDOW_SIZE, |window, cx| {
            let host = cx.new(|cx| ModalHost::new(st, window, cx));
            host_entity = Some(host.clone());

            Root::new(host, window, cx)
        });
        let host = host_entity.unwrap();
        let vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_resize(size(px(1280.), px(860.)));
        (store, host, vcx)
    }

    fn draw(vcx: &mut VisualTestContext) {
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    /// 每种弹窗的宽度（标准像素），以及高度是否撑满。
    fn expected_shape(modal: &OpenModal) -> (f32, bool) {
        match modal {
            OpenModal::DraftRepo
            | OpenModal::IssueLink { .. }
            | OpenModal::InstallLocation { .. }
            | OpenModal::ToolOptions { .. }
            | OpenModal::InstallConfirm(_) => (480., false),
            OpenModal::PluginSetup(_)
            | OpenModal::PluginReview(_)
            | OpenModal::CatalogDetail { .. }
            | OpenModal::CatalogPlugins(_)
            | OpenModal::DraftEditor(_)
            | OpenModal::ShareBadge { .. }
            | OpenModal::CollectionPreview { .. }
            | OpenModal::CollectionShare { .. } => (640., false),
            OpenModal::AppDetail { .. } | OpenModal::AppImport => (800., false),
            OpenModal::DeveloperProfile { .. }
            | OpenModal::RulesManager
            | OpenModal::LaunchpadDiscussion { .. } => (800., true),
            OpenModal::LaunchpadSubmit => (960., false),
        }
    }

    #[gpui::test]
    fn every_modal_keeps_its_size_at_every_interface_scale(cx: &mut TestAppContext) {
        use crate::stores::{DraftEditorTarget, InstallConfirmKind, InstallConfirmRequest};
        use theme::UiScale::*;

        let app = || "acme/tool".to_string();
        let (store, _, mut vcx) = modal_window(cx);
        for modal in [
            OpenModal::AppDetail {
                app_id: app(),
                force_refresh: false,
            },
            OpenModal::DeveloperProfile {
                login: "acme".into(),
            },
            OpenModal::AppImport,
            OpenModal::DraftEditor(DraftEditorTarget::Blank {
                owner: String::new(),
                repo: String::new(),
            }),
            OpenModal::DraftRepo,
            OpenModal::IssueLink { app_id: app() },
            OpenModal::InstallLocation {
                app_id: app(),
                asset: yezi_core::models::InstallLocationAsset {
                    name: "tool.zip".into(),
                    kind: "portable_zip".into(),
                    os: "all".into(),
                },
                selected_asset: None,
                release_target: None,
            },
            OpenModal::ToolOptions {
                app_id: app(),
                name: "Tool".into(),
            },
            OpenModal::PluginSetup(crate::stores::PluginSetup::Providers),
            OpenModal::PluginReview(gpui::WeakEntity::new_invalid()),
            OpenModal::CatalogPlugins(app()),
            OpenModal::CatalogDetail {
                parent: gpui::WeakEntity::new_invalid(),
                request: "fixture".into(),
            },
            OpenModal::RulesManager,
            OpenModal::LaunchpadDiscussion {
                source: gpui::WeakEntity::new_invalid(),
                discussion_repo: "acme/board".into(),
                discussion_number: 1,
                app_id: None,
            },
            OpenModal::LaunchpadSubmit,
            OpenModal::ShareBadge { app_id: app() },
            OpenModal::CollectionPreview {
                title: None,
                note: None,
                app_ids: vec![app()],
            },
            OpenModal::CollectionShare {
                app_ids: vec![app()],
            },
            OpenModal::InstallConfirm(InstallConfirmRequest {
                app_id: app(),
                kind: InstallConfirmKind::DeepLink,
            }),
        ] {
            let (width, fills) = expected_shape(&modal);
            store.update(&mut vcx, |s, cx| s.open_modal(modal.clone(), cx));
            for (window_w, window_h, scale) in [
                (1600., 1000., Scale100),
                (1600., 1000., Scale110),
                (1600., 1000., Scale125),
                (1600., 1000., Scale150),
                (460., 480., Scale100),
            ] {
                let zoom = scale.factor();
                vcx.update(|window, cx| theme::set_ui_scale(scale, Some(window), cx));
                vcx.simulate_resize(size(px(window_w), px(window_h)));
                draw(&mut vcx);
                let label = format!("{modal:?} in {window_w}x{window_h} at {zoom}");
                let shell = vcx.debug_bounds("modal-shell").expect(&label).size;
                let close = |a: gpui::Pixels, b: f32| (f32::from(a) - b).abs() <= 1.;
                let expected = (width * zoom).min(window_w - 40. * zoom);
                assert!(close(shell.width, expected), "{label}: {shell:?}");
                let max_height = (window_h - 40. * zoom) * 0.88;
                assert!(
                    f32::from(shell.height) <= max_height + 1.,
                    "{label}: {shell:?}"
                );
                assert!(
                    !fills || close(shell.height, max_height),
                    "{label}: {shell:?}"
                );
            }
            store.update(&mut vcx, |s, cx| {
                s.navigation.close_all_modals();
                cx.notify();
            });
            draw(&mut vcx);
        }
    }

    /// 背景里的控件再多，Tab 也只在弹窗内的控件之间循环。
    #[gpui::test]
    fn tab_skips_any_number_of_background_controls(cx: &mut TestAppContext) {
        struct Page {
            root: FocusHandle,
            stops: Vec<FocusHandle>,
        }
        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let modal = self
                    .stops
                    .iter()
                    .map(|stop| div().size(px(1.)).track_focus(stop));
                div()
                    .children((0..300).map(|ix| div().id(ix).size(px(1.)).tab_index(0)))
                    .child(div().track_focus(&self.root).children(modal))
            }
        }
        let (page, vcx) = cx.add_window_view(|_, cx| Page {
            root: cx.focus_handle(),
            stops: (0..2).map(|_| cx.focus_handle().tab_stop(true)).collect(),
        });
        let mut step = |forward| {
            vcx.update(|window, cx| {
                let (root, stops) = {
                    let page = page.read(cx);
                    (page.root.clone(), page.stops.clone())
                };
                window.draw(cx).clear(cx);
                if window.focused(cx).is_none() {
                    window.focus(&root, cx);
                }
                cycle_modal_focus(&root, forward, window, cx);
                (
                    root.is_focused(window),
                    stops.iter().position(|stop| stop.is_focused(window)),
                )
            })
        };
        assert_eq!(step(true), (false, Some(0)));
        assert_eq!(step(true), (false, Some(1)));
        assert_eq!(step(true), (false, Some(0)));
        assert_eq!(step(false), (false, Some(1)));
        // 弹窗里没有可聚焦的控件：绕一圈后停在弹窗本身
        page.update(vcx, |page, cx| {
            page.stops.clear();
            cx.notify();
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let root = page.read(cx).root.clone();
            cycle_modal_focus(&root, true, window, cx);
            assert!(root.is_focused(window));
        });
    }

    #[gpui::test]
    fn closing_an_upper_modal_does_not_replay_the_lower_entrance(cx: &mut TestAppContext) {
        let (store, _, mut vcx) = modal_window(cx);
        vcx.update(|_, cx| cx.set_reduce_motion(false));
        // 弹窗内容自身的加载动画按定时器重绘，不在“下一帧”里计数。
        let frames = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
                window.simulate_next_frame(cx)
            })
        };
        let open = |vcx: &mut VisualTestContext, app: &str| {
            store.update(vcx, |s, cx| {
                s.open_modal(
                    OpenModal::AppDetail {
                        app_id: app.into(),
                        force_refresh: false,
                    },
                    cx,
                )
            });
        };
        for app in ["acme/lower", "acme/upper"] {
            open(&mut vcx, app);
            assert!(frames(&mut vcx) > 0, "{app} did not animate in");
            vcx.executor().advance_clock(theme::motion::ENTER_LAYER * 2);
            frames(&mut vcx);
            assert_eq!(frames(&mut vcx), 0, "{app} kept animating");
        }
        store.update(&mut vcx, |s, cx| s.close_top_modal(cx));
        assert_eq!(frames(&mut vcx), 0, "the lower modal animated in again");
    }

    #[gpui::test]
    fn issue24_modal_close_aborts_retained_read_but_commits_accepted_writes(
        cx: &mut TestAppContext,
    ) {
        use crate::app_runtime::{build_tokio_runtime, YeziGlobal};
        use std::cell::Cell;
        use std::rc::Rc;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        use std::sync::Arc;
        use std::time::Duration;
        use yezi_core::runtime::BootstrapOptions;
        struct DropProbe(Arc<AtomicBool>);
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.store(true, SeqCst);
            }
        }
        cx.executor().allow_parking();
        // Open a real ModalHost with no runtime, so construction cannot make a
        // GitHub request. Attach a controlled real Tokio read to the detail slot.
        let (store, host, mut vcx) = modal_window(cx);
        store.update(&mut vcx, |s, cx| {
            s.replace_or_open_app_detail("fixture/modal".into(), false, cx);
        });
        draw(&mut vcx);
        let retained = host.read_with(&vcx, |host, _| app_detail_entity(host));

        let temp = tempfile::tempdir().unwrap();
        let runtime = build_tokio_runtime().unwrap();
        let mut opts = BootstrapOptions::new(runtime.handle().clone());
        opts.data_dir = Some(temp.path().to_path_buf());
        opts.background_tasks = false;
        opts.init_logger = false;
        let core = yezi_core::runtime::CoreRuntime::bootstrap(opts).unwrap();
        crate::test_support::use_offline_catalog_fixture(&core);
        let global = vcx.update(|_, cx| {
            YeziGlobal::init(cx, core.clone(), runtime.clone());
            YeziGlobal::global(cx).clone()
        });

        let started = Arc::new(AtomicBool::new(false));
        let dropped = Arc::new(AtomicBool::new(false));
        let delivered = Rc::new(Cell::new(false));
        let (release_read, held) = tokio::sync::oneshot::channel::<()>();
        retained.update(&mut vcx, |modal, cx| {
            let started = started.clone();
            let dropped = dropped.clone();
            modal.attach_pending_detail_read(
                async move {
                    let _guard = DropProbe(dropped);
                    started.store(true, SeqCst);
                    let _ = held.await;
                },
                delivered.clone(),
                cx,
            );
        });
        crate::test_support::wait_until(cx, |_| started.load(SeqCst));

        core.state
            .db()
            .unwrap()
            .conn()
            .execute_batch(
                "CREATE TABLE issue24_write_audit (value TEXT NOT NULL);
             CREATE TRIGGER issue24_audit_insert AFTER INSERT ON ui_prefs
               WHEN NEW.key = 'ui.trends.opts'
               BEGIN INSERT INTO issue24_write_audit VALUES (NEW.value); END;
             CREATE TRIGGER issue24_audit_update AFTER UPDATE ON ui_prefs
               WHEN NEW.key = 'ui.trends.opts'
               BEGIN INSERT INTO issue24_write_audit VALUES (NEW.value); END;",
            )
            .unwrap();
        let db = core.state.db.clone();
        let (locked, ready) = std::sync::mpsc::channel();
        let (unlock, held_db) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _lock = db.lock().unwrap();
            locked.send(()).unwrap();
            held_db.recv_timeout(Duration::from_secs(5)).unwrap();
        });
        ready.recv_timeout(Duration::from_secs(5)).unwrap();

        const KEY: &str = "ui.trends.opts";
        const DAILY: &str = r#"{"board":"daily"}"#;
        const WEEKLY: &str = r#"{"board":"weekly"}"#;
        vcx.update(|_, cx| {
            drop(global.set_ui_pref(cx, KEY, DAILY.into()));
            drop(global.set_ui_pref(cx, KEY, WEEKLY.into()));
            crate::frame_trace::enable_for_test();
        });
        store.update(&mut vcx, |s, cx| {
            s.close_top_modal(cx);
        });
        draw(&mut vcx);
        crate::test_support::wait_until(cx, |_| dropped.load(SeqCst));
        assert!(
            release_read.send(()).is_err(),
            "Tokio read must already be dropped"
        );
        assert!(
            !delivered.get(),
            "retained entity must not receive old result"
        );
        assert!(!host.read_with(&vcx, |h, _| h.is_open()));
        assert!(vcx.update(|_, _| crate::frame_trace::value("24.read.abort")) >= 1);

        unlock.send(()).unwrap();
        worker.join().unwrap();
        global.writes.flush(&runtime);
        let persisted = yezi_core::db::Database::open(temp.path().join("yezi.db")).unwrap();
        assert_eq!(persisted.get_ui_pref(KEY).unwrap().as_deref(), Some(WEEKLY));
        let mut audit = persisted
            .conn()
            .prepare("SELECT value FROM issue24_write_audit ORDER BY rowid")
            .unwrap();
        let writes = audit
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(writes, [DAILY, WEEKLY]);
        eprintln!("YEZI24_MODAL retained=1 read_aborted=1 late_apply=0 committed=daily,weekly");
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn modal_host_restores_header_triggers_through_nested_escape(cx: &mut TestAppContext) {
        let (store, host, mut vcx) = modal_window(cx);
        store.update(&mut vcx, |s, cx| {
            s.replace_or_open_app_detail("acme/alpha".into(), false, cx)
        });
        draw(&mut vcx);

        for (selector, kind, key) in [
            ("detail-action-share-badge", ModalKind::ShareBadge, "enter"),
            ("detail-owner-link", ModalKind::DeveloperProfile, "space"),
        ] {
            let point = vcx.debug_bounds(selector).unwrap().center();
            vcx.simulate_mouse_down(point, MouseButton::Left, Modifiers::none());
            let trigger = vcx.update(|window, cx| {
                let root = host.read(cx).stack().top().unwrap().focus_handle(cx);
                let trigger = window.focused(cx).unwrap();
                assert!(root.contains(&trigger, window) && !root.is_focused(window));
                trigger
            });
            vcx.simulate_mouse_up(point, MouseButton::Left, Modifiers::none());
            draw(&mut vcx);
            let child = host.read_with(&vcx, |h, cx| {
                assert_eq!(h.stack().len(), 2);
                let entry = h.stack().top().unwrap();
                assert_eq!(entry.kind, kind);
                entry.focus_handle(cx)
            });
            // 同一份弹窗参数也应当创建独立焦点，且一次 Esc 只退一层。
            store.update(&mut vcx, |s, cx| {
                s.open_modal(s.navigation.top_modal().unwrap().clone(), cx)
            });
            draw(&mut vcx);
            vcx.update(|window, cx| {
                let stack = host.read(cx).stack();
                assert_eq!(stack.len(), 3);
                assert!(!child.is_focused(window));
                assert!(stack.top().unwrap().focus_handle(cx).is_focused(window));
            });
            vcx.simulate_keystrokes("escape");
            draw(&mut vcx);
            vcx.update(|window, _| assert!(child.is_focused(window)));
            vcx.simulate_keystrokes("escape");
            draw(&mut vcx);
            vcx.update(|window, _| assert!(trigger.is_focused(window)));

            // GPUI 在抬键时派发键盘 click，与鼠标共用同一处理器。
            vcx.simulate_keystrokes(key);
            vcx.simulate_event(KeyUpEvent {
                keystroke: Keystroke {
                    key: key.into(),
                    key_char: None,
                    modifiers: Modifiers::none(),
                },
            });
            draw(&mut vcx);
            host.read_with(&vcx, |h, _| {
                assert_eq!(h.stack().len(), 2);
                assert_eq!(h.stack().top().unwrap().kind, kind);
            });
            vcx.simulate_keystrokes("escape");
            draw(&mut vcx);
        }
    }

    #[gpui::test]
    fn modal_host_uses_parent_root_when_trigger_disappears(cx: &mut TestAppContext) {
        let (store, host, mut vcx) = modal_window(cx);
        store.update(&mut vcx, |s, cx| {
            s.replace_or_open_app_detail("acme/alpha".into(), false, cx)
        });
        draw(&mut vcx);
        let parent = host.read_with(&vcx, |h, cx| h.stack().top().unwrap().focus_handle(cx));
        // 句柄仍存活但已不在渲染树上，不能成为返回目标。
        let removed = vcx.update(|window, cx| {
            let removed = cx.focus_handle();
            window.focus(&removed, cx);
            store.update(cx, |s, cx| {
                s.open_modal(
                    OpenModal::ShareBadge {
                        app_id: "acme/alpha".into(),
                    },
                    cx,
                )
            });
            removed
        });
        draw(&mut vcx);
        vcx.simulate_keystrokes("escape");
        draw(&mut vcx);
        vcx.update(|window, _| {
            assert!(!removed.is_focused(window));
            assert!(parent.is_focused(window));
        });
        store.update(&mut vcx, |s, cx| {
            s.navigation.close_all_modals();
            cx.notify();
        });
        draw(&mut vcx);
        host.read_with(&vcx, |h, _| assert!(!h.is_open()));
    }

    #[gpui::test]
    fn modal_host_cancels_pending_asset_before_draining_links(cx: &mut TestAppContext) {
        use crate::deeplink_router::DeepLinkRouter;
        use crate::stores::{DownloadTaskMode, InstallConfirmKind, InstallConfirmRequest};

        let (store, host, mut vcx) = modal_window(cx);
        let router = vcx.update(|_, cx| DeepLinkRouter::init(cx, store.clone()));
        for via_escape in [true, false] {
            store.update(&mut vcx, |s, cx| {
                s.downloads.begin_task(
                    "acme/tool",
                    DownloadTaskMode::Install,
                    Some("tool.zip"),
                    None,
                    Default::default(),
                );
                s.open_modal(
                    OpenModal::InstallConfirm(InstallConfirmRequest {
                        app_id: "acme/tool".into(),
                        kind: InstallConfirmKind::UnverifiedAsset {
                            gate_id: 1,
                            asset_name: Some("tool.zip".into()),
                            custom_install_dir: None,
                            is_update: false,
                        },
                    }),
                    cx,
                );
            });
            draw(&mut vcx);
            router.update(&mut vcx, |r, cx| {
                r.dispatch_raw_url("yezi://app/acme/queued", cx)
            });
            router.read_with(&vcx, |r, _| assert_eq!(r.queued_len(), 1));
            let dismiss = |vcx: &mut VisualTestContext| {
                if via_escape {
                    vcx.simulate_keystrokes("escape");
                } else {
                    vcx.simulate_click(point(px(8.), px(8.)), Modifiers::none());
                }
                draw(vcx);
            };
            // 禁止关闭时，焦点、待确认任务、深链队列都保留。
            host.update(&mut vcx, |h, _| {
                h.stack.entries.last_mut().unwrap().is_blocking = true
            });
            dismiss(&mut vcx);
            vcx.update(|window, cx| {
                assert!(host
                    .read(cx)
                    .stack()
                    .top()
                    .unwrap()
                    .focus_handle(cx)
                    .is_focused(window));
                assert!(store.read(cx).downloads.get("acme/tool").is_some());
                assert_eq!(router.read(cx).queued_len(), 1);
            });
            host.update(&mut vcx, |h, _| {
                h.stack.entries.last_mut().unwrap().is_blocking = false
            });
            dismiss(&mut vcx);
            store.read_with(&vcx, |s, cx| {
                assert!(s.downloads.get("acme/tool").is_none());
                assert_eq!(router.read(cx).queued_len(), 0);
                assert_eq!(
                    s.navigation.modal_stack,
                    [OpenModal::AppDetail {
                        app_id: "acme/queued".into(),
                        force_refresh: false
                    }]
                );
            });
        }
    }

    #[gpui::test]
    fn modal_host_switches_app_detail_in_place_without_rebuilding(cx: &mut TestAppContext) {
        let (store, host, mut vcx) = modal_window(cx);
        let sync = |vcx: &mut VisualTestContext| {
            vcx.update(|window, cx| host.update(cx, |h, cx| h.sync_stack(window, cx)));
        };

        store.update(&mut vcx, |s, cx| {
            s.open_modal(
                OpenModal::AppDetail {
                    app_id: "acme/alpha".into(),
                    force_refresh: false,
                },
                cx,
            );
        });
        sync(&mut vcx);
        let first = host.read_with(&vcx, |h, _| app_detail_entity(h));
        let first_id: EntityId = first.entity_id();
        let seq0 = first.read_with(&vcx, |m, _| m.req_seq());

        // 详情内部原地切换：仅递增一次请求序号，宿主复用同一实体
        vcx.update(|window, cx| {
            first.update(cx, |m, cx| {
                m.switch_app("acme/beta".into(), false, window, cx)
            });
        });
        sync(&mut vcx);
        let after_switch = host.read_with(&vcx, |h, _| app_detail_entity(h));
        assert_eq!(after_switch.entity_id(), first_id);
        after_switch.read_with(&vcx, |m, _| {
            assert_eq!(m.current_app_id(), "acme/beta");
            assert_eq!(m.req_seq(), seq0 + 1);
        });
        host.read_with(&vcx, |h, _| assert_eq!(h.stack().len(), 1));

        // 外部替换（深链 / 开发者主页）：同一实体重置到新应用
        store.update(&mut vcx, |s, cx| {
            s.replace_or_open_app_detail("acme/gamma".into(), false, cx);
        });
        sync(&mut vcx);
        let after_replace = host.read_with(&vcx, |h, _| app_detail_entity(h));
        assert_eq!(after_replace.entity_id(), first_id);
        after_replace.read_with(&vcx, |m, _| {
            assert_eq!(m.current_app_id(), "acme/gamma");
            assert_eq!(m.req_seq(), seq0 + 2);
        });
    }
}
