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
        let changed = self.navigation.navigate(view);
        if changed {
            self.platform_filter.clear_view_counts_on_switch();
        }
        cx.notify();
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
        let closed = self.navigation.close_top_modal();
        if closed.is_some() {
            cx.notify();
        }
        closed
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

    pub fn remove_install_confirm_modal(&mut self, cx: &mut Context<Self>) -> bool {
        let before = self.navigation.modal_stack.len();
        if let Some(pos) = self
            .navigation
            .modal_stack
            .iter()
            .rposition(|m| matches!(m, OpenModal::InstallConfirm(_)))
        {
            self.navigation.modal_stack.remove(pos);
        }
        let changed = self.navigation.modal_stack.len() != before;
        if changed {
            cx.notify();
        }
        changed
    }

    /// 取消安全门禁确认弹窗并清理挂起状态。
    pub fn cancel_install_confirm(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        self.remove_install_confirm_modal(cx);
        if matches!(request.kind, InstallConfirmKind::UnverifiedAsset { .. }) {
            // 门禁挂起的任务可能仍处于活跃态，`dismiss_task` 对活跃任务无效，需直接移除。
            self.downloads.remove_task(&request.app_id);
        }
        cx.notify();
    }

    /// 确认安全门禁弹窗，按请求类型继续安装或以 `allow_unverified = true` 重试。
    pub fn confirm_install_from_gate(
        &mut self,
        request: &InstallConfirmRequest,
        cx: &mut Context<Self>,
    ) {
        self.remove_install_confirm_modal(cx);
        match &request.kind {
            InstallConfirmKind::DeepLink => {
                self.quick_install(&request.app_id, cx);
            }
            InstallConfirmKind::UnverifiedAsset {
                asset_name,
                custom_install_dir,
                is_update,
            } => {
                self.install_app_with_options(
                    &request.app_id,
                    asset_name.clone(),
                    custom_install_dir.clone(),
                    *is_update,
                    true,
                    cx,
                );
            }
        }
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
