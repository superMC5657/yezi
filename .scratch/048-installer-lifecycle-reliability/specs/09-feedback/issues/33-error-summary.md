# Issue 33 · 统一错误原因与操作摘要，消除重复前缀

Status: resolved
Blocked by: 15, 16, 32

[S09 · 双壳反馈、错误分类与可访问性](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P3-01**。直接前置为 [15](../../04-downloads/issues/15-task-terminal.md)、[16](../../05-selection-results/issues/16-external-outcome.md)、[32](32-visible-feedback.md)。直接后续为 [34](34-locale-accessibility.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

后台 dpkg 失败可能展示“安装失败，dpkg 安装失败……”。纯文本拼接也可能掩盖实际工具、阶段及原因。

## 生产入口

- `installer/platform/linux.rs:470`
- `crates/yezi-core/src/services/installer_install.rs:16`
- `apps/tauri/src-tauri/src/commands.rs:674`
- `apps/tauri/src/app/hooks/useInstallState.ts:216`
- `apps/gpui/src/stores/app_store/install.rs:126`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 共享结果保留操作、阶段、原因码、可选工具、退出状态及受限诊断。两端渲染时只添加一次操作摘要，兼容旧字符串错误及已有未校验资产批准流程。
2. 用户可见错误过滤机器前缀、令牌和控制字符，保留实际原因。取消只依赖类型化结果或明确的旧协议标记，禁止按文案包含词判定。

## 实施验收清单

- [x] 同一个错误经过 Tauri 命令序列化、前端客户端、详情、后台 Toast 和 GPUI 真实回调，均最多一层摘要，下载、升级、安装和批量的动作名正确。
- [x] 普通错误中含“取消纳管”“中止”“1602”仍为失败。注入来源明确的下载、授权、向导取消回执并分别核对显示，拒绝授权仍为失败。
- [x] 校验无清单确认令牌仍可被程序使用，标题、正文、Toast 和日志均不泄漏令牌。

## 边界与交付

不依赖正则批量剥除第三方安装器的自然语言错误前缀。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

**S09 · 共享包管理器结果**。基线 f55ee5d5，e196ad61；合法系统安装交接中的正常退出/非零退出只使用隔离进程夹具，未在宿主安装软件。Core 按 `system_handoff` 报告真实工具、可选退出码、操作、原因和有界脱敏诊断；不把 127 推定为拒绝授权或 dpkg 内部失败。两壳保留结构化回执，界面自己选择一次操作摘要。旧批准数据仍在受限机器通道传递，不投影到正文/任务记录中。
Linux 独立 target：Core 安装服务组 8/8；`package_runner_preserves_the_system_authorization_result`、单独的日志令牌脱敏用例各 1/1。Tauri TypeScript 类型检查、安装 Hook 与错误投影定向两套测试 59/59；代码合并前 Core/Desktop/Net strict Clippy 通过。Tauri Rust IPC 与 GPUI 真队列（`package_command_ipc_keeps_public_fields_separate_from_the_diagnostic` 和 `package_error_in_real_queue_retains_diagnostics_without_nested_operation_summary`）留待集成候选。跨壳批次/所有操作组合、原生包管理器的权限提示未在本分支验证，故不据此标整单完成。

集成候选 2bb3fee3：package_error_in_real_queue_retains_diagnostics_without_nested_operation_summary 在 Linux 的真实 GPUI 队列通过；不以单条队列回执推断所有操作、批次与两个平台的授权状态。

候选 2bb3fee3 的 Linux Tauri Rust 实际命令序列化测试 package_command_ipc_keeps_public_fields_separate_from_the_diagnostic 已通过（yezi-tauri 3/3），配套 GPUI 队列也通过。补充此处执行证明，不代替不同原生系统的交互式授权。

补验（bb04899d 后）：详情消费同一错误适配器，而非把真实结构化错误显示成 [object Object]；在线计划拒绝授权与含“取消纳管”“中止”“1602”的普通字符串仍为失败。既有案例真实命令序列化、批准凭据 IPC 与 GPUI 队列已运行；新 Tauri 合计五套 Vitest 109/109（含两类 Hook、IPC、活动详情及下载行），tsc 通过，GPU 窗口和新增 Rust 用例另作集成检查。

续验：真实 Tauri 客户端将包工具 127 保留为授权/启动失败而非取消，独立字段与脱敏文案分离。Hook 覆盖同一原因的下载/安装/升级/批量操作，分别断言一层正确标题、原因不重复和批次无单项 Toast；同一文案中的 1602、中止、取消纳管仍失败。真实系统授权窗口属于 S10，已保留生产端结构化回执、现有确认令牌 IPC 往返与日志检查。

更新绑定预检与下载失败复用既有用户错误投影，不给后台提示附加 Error: 或原始机器批准前缀；保留原操作名、原因和应用归属。Linux Tauri 安装 Hook、批量状态 Hook、IPC 尝试归属三套 92/92，tsc 通过。GPUI 预检改走共享脱敏，集成复验见 32。

9442a52c、27add128，Linux eb352b45：同一结构化 system_handoff/process_exit/受限诊断契约实测 Tauri Rust 命令序列化、真实 TS IPC 客户端、Hook/详情与后台 Toast、GPUI 实际队列；按下载/安装/升级/批次分别核对，非零和含“取消纳管/中止/1602”的普通错误仍是失败，三种来源明确的取消另行投影。无摘要批准仍由受限机器通道校验，含 `public_logs_never_keep_an_approval_ticket` 和已执行的双壳公开投影检查。三项原始行为验收有证；按执行入口，状态仍待直接前置 15/16 完成并独立复验，不将原生安装器授权窗口当作已跑。

前置 15、16、32 已验收。b89fa663、7d34149c：相同结构化拒绝结果保留动作及来源，不从数字 127 或自然语言推断取消；Tauri 真实 IPC、详情、单项及批次 Hook/Toast 定向 101/101。GPUI 真实队列验证三种动作的标题和原因，5e911482 的 `checksum_gate_window_uses_public_copy_but_retries_the_private_ticket` 验证实际绘制的校验弹窗标题/正文、任务/Toast 均不暴露批准令牌，确认后原机器凭据仍能重试。873727c6 的 `actual_shell_diagnostic_log_and_export_keep_the_reason_but_not_the_approval` 同时检验两壳日志目标的实际文件和导出 ZIP；不声称在真实系统授权弹窗执行。
