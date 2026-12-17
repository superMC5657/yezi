# Issue 32 · 仅在同应用反馈确实可见时抑制 Toast

Status: resolved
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

- [x] 用真实 ModalShell 与真实安装 Hook 复现先开确认、再挂载详情的顺序，也测相反顺序。GPUI 走真实导航与审核层判定。
- [x] 同应用内联可见时 Toast=0。被遮挡、已关闭、切换到其他应用时 Toast=1 且可见。覆盖仅下载、安装、更新、授权取消及安装器取消。
- [x] 延迟重放或视图重开不重复通知。批量混合成功、失败、取消后只产生一份汇总，能定位每个失败。

## 边界与交付

不要求两壳复用窗口栈实现，要求相同用户可观察行为。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

基线 f55ee5d5。真实 ModalShell + 安装 Hook 的红灯：确认窗先挂载、详情后挂载，后台安装器取消误得 0 次 Toast（反序为 1）；9ed40ee0 修正实际层级/同层顺序/独立审核层与焦点，279e2e4b 修正成功归属。Linux `pnpm --dir apps/tauri exec vitest run src/components/ModalShell.test.tsx src/components/useModalA11y.test.tsx src/app/hooks/useInstallState.test.tsx`：84/84；tsc --noEmit 通过。包含真实 DOM 弹窗、遮挡两种顺序、隐藏 tab、延迟结果与重开、安装/更新/仅下载成功及授权/安装器取消、Tab/Escape；IPC 是受控替身。
GPUI 由实际 ReviewLayer 的同一可见判定决定是否抑制 Toast；真实 AppStore 队列测试 `separate_review_layer_keeps_the_covered_detail_failure_visible` 和既有焦点/混合批次测试待集成运行。原生视窗显示与系统辅助技术均未冒充测试。

集成候选 2bb3fee3：Linux 实际 GPUI ReviewLayer 与队列的 separate_review_layer_keeps_the_covered_detail_failure_visible、authorization_and_background_download_use_the_visible_modal、only_background_install_failures_need_a_toast 均通过。结合双顺序真实 ModalShell/Hook 组件用例，可确认遮挡判定；完整操作组合及原生绘制不据此判定。

补验（bb04899d 后）：实际 Tauri Hook+Modal 复测同 tick 摘要错误与命令回执、随后重复帧并重开详情，仅出现一次可见错误。生产批量 Hook 真实交付 1 成功/1 失败/1 取消，并检查保留对应 App ID 的具体失败、一次汇总而无逐项通知（`useMyAppsState` 15/15）。对应 GPUI 既有 bonding 混合队列增加逐项可定位断言，并由实际回调回归跨下载/安装后台通知，交集成统一跑；原生屏幕未运行。

续验：同一普通下载、授权取消、安装向导取消，分别在已显示同应用详情、被高层遮挡、已关闭或切换应用后投递真实 Hook 回执，共 12 例，Tauri 获准确的 0/1 Toast；批次失败仍由应用 ID 定位，单一汇总。新增 GPUI `cancellation_toast_follows_focus_for_download_authorization_and_installer_stages` 同矩阵并复开检查无重复，待集成结果。

独立运行 GPUI 真实 AppStore 回执，下载/授权/安装器取消在四个界面位置组成的 12 种组合及关闭重开通过；每个场景单独使用 ToastStore 并核对消息 ID。Tauri 单 worker 真 Hook/Modal、独立 GPUI 混合批次都验证一份汇总和可定位失败。非原生 GUI 绘制；未把未独立实测的所有操作/位置笛卡尔积计为通过。

更新预检（读取既有文件、尚未下载）失败现在同样保留失败应用和原因，再按回执到达时的可见性通知。真实 Tauri Hook 分别测试详情可见、后台和批量，Toast 为 0/1/0；批量继续由外层统一汇总。GPUI 同一预检队列新增 update_preflight_failure_remains_locatable_without_dispatch，两项中第一项预检失败、第二项成功且仅一个批量汇总。

9442a52c、27add128，Linux eb352b45：Tauri 真 ModalShell+Hook、GPUI 真队列和覆盖层分别对 安装/升级/仅下载 × 成功/普通包错误 × 同应用可见/被覆盖/已关/另一应用 做 24 案，另跑三种取消 × 四种可见状态。验证内联可见时 Toast=0，其余为一次、颜色/所属应用/原因正确；迟到帧/重开不重复。预检与下载错误也保留逐应用可定位原因；混合批次只有一条汇总。Tauri 定向 95/95、tsc；GPUI `noncancelled_receipts_follow_actual_visible_detail_and_do_not_repeat`、`cancellation_toast_follows_focus_for_download_authorization_and_installer_stages` 及 `update_preflight_failure_remains_locatable_without_dispatch` 已通过。不宣称实际系统授权窗口或原生绘制已测。
