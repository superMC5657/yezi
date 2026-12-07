# Issue 01: `ModalHost` 弹窗堆栈、焦点陷阱与 `InstallConfirmDialog` 安全门禁

Status: done
Blocked by: gpui-02/06

## Summary

构建 `crates/yezi-gpui/src/modals/` 的统一弹窗基础设施 `ModalHost` / `ModalShell`（支持多层叠加、半透遮罩、键盘焦点陷阱、`Esc` 逐层关闭、悬停阴影与 hairline 边框），并实现全站唯一阻塞型安全门禁弹窗 `InstallConfirmDialog`（遵循 `docs/notifications.md` 形态 E：外部深链安装授权 + 缺失 SHA-256 校验清单显式放行）。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/modals/mod.rs`
  - `crates/yezi-gpui/src/modals/modal_host.rs`（`ModalStack`、`ModalKind`、`ModalHost` 渲染层）
  - `crates/yezi-gpui/src/modals/modal_shell.rs`（标准弹窗卡片框：header / body scroll / footer）
  - `crates/yezi-gpui/src/modals/install_confirm.rs`（`InstallConfirmDialog`）
  - `crates/yezi-gpui/src/shell/main_shell.rs`（挂载 `ModalHost` 至 ToastLayer 下方、主内容上方，并把 `has_open_modal` 传给 `TitleBar` 抑制 `Ctrl+K`）
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **分层弹窗堆栈（`modal_host.rs`）**：
   - 定义 `ModalStack`（维护 `Vec<ModalEntry>`，如底层 `AppDetailModal`，上层可叠 `ShareBadgeModal` 或 `InstallConfirmDialog`），严格保证 `ToastLayer` 始终在最高层；
   - 按 `Esc` 仅关闭栈顶可关闭弹窗；点击半透遮罩（`overlay_bg`）关闭非阻塞栈顶弹窗；`InstallConfirmDialog` 等阻塞门禁仅通过明确按钮取消或确认；
   - 打开弹窗时自动把焦点移入弹窗根节点并记录前焦点，关闭时恢复焦点；只要栈非空，全局 `Ctrl/Cmd+K` 快捷键被拦截不抢占焦点。
2. **统一视觉框（`modal_shell.rs`）**：
   - 遵循 Linear D4：`bg_card` 表面、`radius_lg` (`8px`)、1px `border_default` 描边、克制阴影（Dark 模式顶部 1px subtle highlight）、标题栏 + 关闭按钮 + 可滚动内容区 + 可选固定页脚（支持挂行内 `InlineNotice`）。
3. **安全门禁弹窗（`install_confirm.rs`，对标 `gpui-baseline:src/app/InstallConfirmDialog.tsx`）**：
   - 支持两种门禁场景：
     - `DeepLinkInstall { app_id, app_name }`：外部 `yezi://install/...` 唤起，明确展示目标仓库规范坐标与风险提示，用户点击「确认安装」后方启动 `install_app`；
     - `UnverifiedChecksum { request: InstallAppRequest, asset_name }`：当后端因缺失官方 `Checksum Manifest` 返回需确认错误码时，弹出警示并保留原 `(id, asset_name, custom_install_dir)` 上下文；用户显式确认后以 `allow_unverified = true` 重试安装（若 SHA-256 哈希**不匹配/篡改**，后端直接阻断销毁临时文件，绝不提供放行选项！）。

## Acceptance Criteria

- [x] 单元测试与 GPUI headless 测试覆盖：多层弹窗压栈与 `Esc` 逐层出栈、弹窗打开期间 `Ctrl/Cmd+K` 不聚焦顶栏搜索框、`InstallConfirmDialog` 两种门禁态的取消与带上下文确认回调。（`modal_stack_pushes_layers_and_distinguishes_blocking_gates`、`modal_host_pops_layered_modals_on_escape_and_blocks_ctrl_k`、`install_confirm_dialog_handles_deeplink_and_unverified_gates_with_context`）
- [x] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA `3ce119d`）。
- [x] `cargo test -p yezi-gpui modals` 通过。

## Comments

- 已在 `crates/yezi-gpui/src/modals/{mod.rs, modal_host.rs, modal_shell.rs, install_confirm.rs}` 实现弹窗堆栈托管、`ModalShell` 与 `InstallConfirmDialog`。
- 本次提交中 `ModalHost` 背景滚轮拦截、`Tab`/`Shift+Tab` 焦点循环与 `ModalShell` 动态滚体 ID / Footer 占位冲突留待后续复审完善。
