# Issue 32 · 仅在同应用反馈确实可见时抑制 Toast

Status: ready-for-agent
Blocked by: none

[S09 · 双壳反馈、错误分类与可访问性](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-07**。没有直接前置。直接后续为 [33](33-error-summary.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

确认弹窗视觉层级为 200，后挂载的详情为 101。旧逻辑把详情视为可见，后台失败 Toast 数为零。GPUI 独立审核层也可能遮挡详情。

## 生产入口

- `apps/tauri/src/{components/useModalA11y.ts:7,components/ModalShell.tsx:16,app/hooks/useInstallState.ts:18,App.tsx:637}`
- `apps/gpui/src/{stores/app_store/install.rs:83,stores/app_store/install/queue.rs:539,shell/main_shell.rs:205,shell/uninstall_review.rs:85}`

行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 共享的操作结果和归属来自 Core。实际视觉层、交互遮挡、焦点及反馈区域是否挂载由各壳判断，按结果到达时的状态决定通知。
2. Tauri 使用真实层级和同层顺序，GPUI 包含独立 review 层。覆盖不可见 tab、切换应用、弹窗关闭及延迟结果。保持焦点陷阱和 Esc 行为。
3. 同一结果只发一次可见通知，任务列表保留历史。批量执行只给汇总和可定位的逐项原因，不重复弹出每个子任务的 Toast。

## 实施验收清单

- [ ] 用真实 ModalShell 与真实安装 Hook 复现先开确认、再挂载详情的顺序，也测相反顺序。GPUI 走真实导航与审核层判定。
- [ ] 同应用内联可见时 Toast=0。被遮挡、已关闭、切换到其他应用时 Toast=1 且可见。覆盖仅下载、安装、更新、授权取消及安装器取消。
- [ ] 延迟重放或视图重开不重复通知。批量混合成功、失败、取消后只产生一份汇总，能定位每个失败。

## 边界与交付

不要求两壳复用窗口栈实现，要求相同用户可观察行为。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
