//! 统一分层弹窗托管壳（`ModalHost` / `ModalStack`）：
//! 维护 `Vec<ModalEntry>` 分层堆栈、半透遮罩点击关闭、`Esc` 逐层关闭与键盘焦点陷阱。

use crate::modals::app_detail::AppDetailModal;
use crate::modals::app_import::AppImportModal;
use crate::modals::collection_preview::CollectionPreviewModal;
use crate::modals::collection_share::CollectionShareModal;
use crate::modals::developer_profile::DeveloperProfileModal;
use crate::modals::install_confirm::InstallConfirmDialog;
use crate::modals::launchpad_discussion::LaunchpadDiscussionModal;
use crate::modals::launchpad_submit::LaunchpadSubmitModal;
use crate::modals::modal_shell::ModalLayer;
use crate::modals::rules_manager::RulesManagerModal;
use crate::modals::share_badge::ShareBadgeModal;
use crate::stores::{AppStore, OpenModal};
use crate::theme::YeziTheme;
use gpui::{
    actions, div, px, AnyElement, App, AppContext as _, Context, Entity, FocusHandle,
    Focusable as _, Global, InteractiveElement as _, IntoElement, KeyBinding, MouseButton,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::input::Escape as InputEscape;

actions!(yezi_modal, [ModalEscape]);

#[derive(Default)]
struct ModalKeybindingsInitialized;
impl Global for ModalKeybindingsInitialized {}

/// 幂等注册弹窗宿主快捷键（`Escape` 关闭栈顶可关闭弹窗）。
pub fn init_keybindings(cx: &mut App) {
    if cx.has_global::<ModalKeybindingsInitialized>() {
        return;
    }
    cx.set_global(ModalKeybindingsInitialized);
    cx.bind_keys([KeyBinding::new("escape", ModalEscape, Some("YeziModal"))]);
}

/// 弹窗种类标识（9 个业务弹窗 + 1 个阻塞型安全门禁弹窗）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModalKind {
    AppDetail,
    DeveloperProfile,
    AppImport,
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
            OpenModal::AppImport => Self::AppImport,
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
            Self::InstallConfirm => ModalLayer::Confirm,
            Self::ShareBadge | Self::CollectionShare | Self::LaunchpadSubmit => ModalLayer::Top,
            _ => ModalLayer::Base,
        }
    }

    pub const fn is_blocking(self) -> bool {
        matches!(self, Self::InstallConfirm)
    }
}

/// 弹窗实例句柄（按栈条目持久化，避免上层压栈或重渲染重建底层状态）。
pub enum ModalViewInstance {
    AppDetail(Entity<AppDetailModal>),
    AppImport(Entity<AppImportModal>),
    CollectionPreview(Entity<CollectionPreviewModal>),
    CollectionShare(Entity<CollectionShareModal>),
    DeveloperProfile(Entity<DeveloperProfileModal>),
    InstallConfirm(Entity<InstallConfirmDialog>),
    LaunchpadDiscussion(Entity<LaunchpadDiscussionModal>),
    LaunchpadSubmit(Entity<LaunchpadSubmitModal>),
    RulesManager(Entity<RulesManagerModal>),
    ShareBadge(Entity<ShareBadgeModal>),
}

impl ModalViewInstance {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::AppDetail(entity) => entity.read(cx).focus_handle(cx),
            Self::AppImport(entity) => entity.read(cx).focus_handle(cx),
            Self::CollectionPreview(entity) => entity.read(cx).focus_handle(cx),
            Self::CollectionShare(entity) => entity.read(cx).focus_handle(cx),
            Self::DeveloperProfile(entity) => entity.read(cx).focus_handle(cx),
            Self::InstallConfirm(entity) => entity.read(cx).focus_handle(cx),
            Self::LaunchpadDiscussion(entity) => entity.read(cx).focus_handle(cx),
            Self::LaunchpadSubmit(entity) => entity.read(cx).focus_handle(cx),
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
            Self::CollectionPreview(entity) => entity.clone().into_any_element(),
            Self::CollectionShare(entity) => entity.clone().into_any_element(),
            Self::DeveloperProfile(entity) => entity.clone().into_any_element(),
            Self::InstallConfirm(entity) => entity.clone().into_any_element(),
            Self::LaunchpadDiscussion(entity) => entity.clone().into_any_element(),
            Self::LaunchpadSubmit(entity) => entity.clone().into_any_element(),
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

        let prev_top = self.entries.last().map(|e| e.spec.clone());
        let mut old_slots: Vec<Option<ModalEntry>> = std::mem::take(&mut self.entries)
            .into_iter()
            .map(Some)
            .collect();
        let mut next_entries = Vec::with_capacity(desired.len());

        for spec in desired {
            if let Some(pos) = old_slots
                .iter()
                .position(|slot| slot.as_ref().is_some_and(|e| &e.spec == spec))
            {
                if let Some(existing) = old_slots[pos].take() {
                    next_entries.push(existing);
                }
            } else {
                next_entries.push(build_modal_entry(spec.clone(), app_store, window, cx));
            }
        }

        self.entries = next_entries;
        let next_top = self.entries.last().map(|e| &e.spec);
        prev_top.as_ref() != next_top
    }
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
        OpenModal::AppImport => {
            let store = app_store.clone();
            let entity = cx.new(|cx| AppImportModal::new(store, cx));
            ModalViewInstance::AppImport(entity)
        }
        OpenModal::DeveloperProfile { login } => {
            let store = app_store.clone();
            let dev_login = login.clone();
            let entity = cx.new(|cx| DeveloperProfileModal::new(store, dev_login, window, cx));
            ModalViewInstance::DeveloperProfile(entity)
        }
        OpenModal::RulesManager => {
            let store = app_store.clone();
            let entity = cx.new(|cx| RulesManagerModal::new(store, window, cx));
            ModalViewInstance::RulesManager(entity)
        }
        OpenModal::LaunchpadDiscussion {
            discussion_repo,
            discussion_number,
            app_id,
        } => {
            let store = app_store.clone();
            let repo = discussion_repo.clone();
            let num = *discussion_number;
            let aid = app_id.clone();
            let entity =
                cx.new(|cx| LaunchpadDiscussionModal::new(store, repo, num, aid, window, cx));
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
    }
}

/// 统一弹窗宿主视图：挂载于 `MainShellView` 主内容上方、`ToastLayer` 下方。
pub struct ModalHost {
    app_store: Entity<AppStore>,
    stack: ModalStack,
    previous_focus: Option<FocusHandle>,
    mouse_down_on_backdrop: bool,
    _subscription: Subscription,
}

impl ModalHost {
    pub fn new(app_store: Entity<AppStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        init_keybindings(cx);
        let subscription = cx.observe_in(&app_store, window, |this, _, window, cx| {
            this.sync_stack(window, cx);
            cx.notify();
        });
        let mut host = Self {
            app_store,
            stack: ModalStack::new(),
            previous_focus: None,
            mouse_down_on_backdrop: false,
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
        let desired = self.app_store.read(cx).navigation.modal_stack.clone();
        let was_empty = self.stack.is_empty();
        let top_changed = self.stack.sync_with(&desired, &self.app_store, window, cx);
        let is_empty = self.stack.is_empty();

        if was_empty && !is_empty {
            self.previous_focus = window.focused(cx);
        }

        if !is_empty && top_changed {
            if let Some(top) = self.stack.top() {
                let target_focus = top.focus_handle(cx);
                window.focus(&target_focus, cx);
            }
        } else if !was_empty && is_empty {
            if let Some(prev) = self.previous_focus.take() {
                window.focus(&prev, cx);
            }
        }
    }

    fn handle_escape(&mut self, cx: &mut Context<Self>) {
        if !self.stack.can_close_top_on_escape() {
            return;
        }
        self.app_store.update(cx, |store, cx| {
            store.close_top_modal(cx);
        });
    }

    fn handle_backdrop_click(&mut self, cx: &mut Context<Self>) {
        let pressed = self.mouse_down_on_backdrop;
        self.mouse_down_on_backdrop = false;
        if !pressed || !self.stack.can_close_top_on_backdrop() {
            return;
        }
        self.app_store.update(cx, |store, cx| {
            store.close_top_modal(cx);
        });
    }
}

impl Render for ModalHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_stack(window, cx);
        if self.stack.is_empty() {
            return div().into_any_element();
        }

        let theme = YeziTheme::global(cx);
        let palette = &theme.palette;
        let last_idx = self.stack.len().saturating_sub(1);

        let mut layers: Vec<AnyElement> = Vec::with_capacity(self.stack.len());
        for (ix, entry) in self.stack.entries().iter().enumerate() {
            let is_top = ix == last_idx;
            let backdrop_bg = if ix == 0 {
                palette.overlay_bg
            } else {
                palette.overlay_bg.alpha(0.32)
            };
            let content = entry.view.render_element(is_top, &self.app_store, cx);

            let layer_el = if is_top {
                div()
                    .id(("yezi-modal-layer", ix))
                    .key_context("YeziModal")
                    .on_action(cx.listener(|this, _: &ModalEscape, _, cx| {
                        this.handle_escape(cx);
                    }))
                    .on_action(cx.listener(|this, _: &InputEscape, _, cx| {
                        this.handle_escape(cx);
                    }))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(20.0))
                    .bg(backdrop_bg)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.mouse_down_on_backdrop = true;
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.handle_backdrop_click(cx);
                    }))
                    .child(content)
                    .into_any_element()
            } else {
                div()
                    .id(("yezi-modal-layer", ix))
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(20.0))
                    .bg(backdrop_bg)
                    .child(content)
                    .into_any_element()
            };
            layers.push(layer_el);
        }

        div()
            .id("yezi-modal-host")
            .absolute()
            .inset_0()
            .children(layers)
            .into_any_element()
    }
}
