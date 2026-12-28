//! 导航与弹窗栈：视图切换、深链导航、模态框开关、安装门禁确认与滚动位置记忆。

use super::*;

impl AppStore {
    // ── 导航与弹窗指令 ─────────────────────────────────────────────────────────

    pub fn current_view(&self) -> ViewType {
        self.navigation.current_view
    }

    pub fn navigate(&mut self, view: ViewType, cx: &mut Context<Self>) -> bool {
        let changed = self.navigation.navigate(view);
        if changed {
            if view == ViewType::Installed {
                self.refresh_installed_apps(cx);
            }
            self.platform_filter.clear_view_counts_on_switch();
            cx.notify();
        }
        changed
    }

    pub fn navigate_with_focus(
        &mut self,
        view: ViewType,
        focus: Option<ViewFocus>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.navigation.view_focus = focus;
        let changed = self.navigate(view, cx);
        if !changed {
            cx.notify();
        }
        changed
    }

    pub fn open_category(&mut self, category: impl Into<String>, cx: &mut Context<Self>) {
        let prev = self.navigation.current_view;
        self.navigation.open_category(category);
        if self.navigation.current_view != prev {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
    }

    pub fn open_launchpad_item(&mut self, app_id: impl Into<String>, cx: &mut Context<Self>) {
        let prev = self.navigation.current_view;
        self.navigation.open_launchpad_item(app_id);
        if self.navigation.current_view != prev {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
    }

    pub fn navigate_str(&mut self, raw: &str, cx: &mut Context<Self>) -> bool {
        let prev = self.navigation.current_view;
        let ok = self.navigation.navigate_str(raw);
        if ok && self.navigation.current_view != prev {
            if self.navigation.current_view == ViewType::Installed {
                self.refresh_installed_apps(cx);
            }
            self.platform_filter.clear_view_counts_on_switch();
        }
        if ok {
            cx.notify();
        }
        ok
    }

    pub fn open_modal(&mut self, modal: OpenModal, cx: &mut Context<Self>) {
        self.navigation.push_modal(modal);
        cx.notify();
    }

    pub fn close_top_modal(&mut self, cx: &mut Context<Self>) -> Option<OpenModal> {
        if let Some(OpenModal::InstallConfirm(req)) = self.navigation.top_modal().cloned() {
            self.cancel_install_confirm(&req, cx);
            return Some(OpenModal::InstallConfirm(req));
        }
        let closed = self.navigation.close_top_modal();
        if closed.is_some() {
            cx.notify();
        }
        closed
    }

    /// 关闭指定弹窗，不论它是否在栈顶；其余弹窗不受影响。
    pub fn close_modal(&mut self, modal: &OpenModal, cx: &mut Context<Self>) {
        let stack = &mut self.navigation.modal_stack;
        if let Some(ix) = stack.iter().rposition(|open| open == modal) {
            stack.remove(ix);
            cx.notify();
        }
    }

    /// 收起应用详情与开发者主页，露出下面的页面；正在填写的弹窗保留。
    pub fn close_detail_modals(&mut self, cx: &mut Context<Self>) {
        self.navigation.modal_stack.retain(|open| {
            !matches!(
                open,
                OpenModal::AppDetail { .. } | OpenModal::DeveloperProfile { .. }
            )
        });
        cx.notify();
    }

    /// 打开广场项目弹窗：同一项目已经打开时保持原样，评论草稿不丢；其他项目的弹窗被替换。
    pub fn open_launchpad_project(&mut self, modal: OpenModal, cx: &mut Context<Self>) {
        let stack = &mut self.navigation.modal_stack;
        stack.retain(|open| {
            open == &modal || !matches!(open, OpenModal::LaunchpadDiscussion { .. })
        });
        if !stack.contains(&modal) {
            self.navigation.push_modal(modal);
        }
        cx.notify();
    }

    pub fn replace_or_open_app_detail(
        &mut self,
        app_id: String,
        force_refresh: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(OpenModal::AppDetail {
            app_id: existing_id,
            force_refresh: existing_force,
        }) = self.navigation.modal_stack.last_mut()
        {
            *existing_id = app_id;
            *existing_force = force_refresh;
            cx.notify();
            return;
        }
        self.open_modal(
            OpenModal::AppDetail {
                app_id,
                force_refresh,
            },
            cx,
        );
    }

    pub fn has_blocking_modal(&self) -> bool {
        self.navigation
            .modal_stack
            .iter()
            .any(|m| matches!(m, OpenModal::InstallConfirm(_)))
    }

    fn take_install_confirm(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(self.navigation.top_modal(), Some(OpenModal::InstallConfirm(top)) if top == request)
        {
            return false;
        }
        self.navigation.close_top_modal();
        cx.notify();
        true
    }

    pub fn cancel_install_confirm(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.take_install_confirm(request, cx) {
            return;
        }
        if let InstallConfirmKind::UnverifiedAsset { gate_id, .. } = request.kind {
            self.downloads.remove_task(&request.app_id);
            self.resolve_install_gate(gate_id, false, cx);
        }
        self.show_next_gate(cx);
    }

    pub fn confirm_install_from_gate(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        if !self.take_install_confirm(request, cx) {
            return;
        }
        match request.kind {
            InstallConfirmKind::DeepLink => self.quick_install(&request.app_id, cx),
            InstallConfirmKind::UnverifiedAsset { gate_id, .. } => {
                self.resolve_install_gate(gate_id, true, cx);
            }
        }
        self.show_next_gate(cx);
    }

    pub fn save_scroll_offset(&mut self, view: ViewType, offset: f32) {
        self.navigation.save_scroll_offset(view, offset);
    }

    pub fn scroll_offset(&self, view: ViewType) -> f32 {
        let is_home_searching =
            view == ViewType::Home && !self.catalog.search_query.trim().is_empty();
        self.navigation.scroll_offset(view, is_home_searching)
    }
}
