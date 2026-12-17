# Issue 15 · 统一完整性失败、任务终态和快照重同步

Status: resolved
Blocked by: 13

[S04 · 下载取消、超时与完整性终态](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-10**。直接前置为 [13](13-early-cancel.md)。直接后续为 [18](../../05-selection-results/issues/18-download-only-formats.md)、[33](../../09-feedback/issues/33-error-summary.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

下载校验异常被压成普通错误。命令先返回、事件后到时 Tauri 会过滤迟到事件，GPUI 仍可能保留 tampered。

## 生产入口

- `installer/{download.rs:50,downloader_http.rs:347,engine.rs:88}`
- `crates/yezi-core/src/{runtime.rs,services/installer_download.rs,services/installer_install.rs}`
- `apps/tauri/src/{services/api/installer.ts:330,app/hooks/useDownloadTasks.ts:180}`
- `apps/gpui/src/stores/download_store.rs:167`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 让校验异常作为安装和仅下载的最终结构化结果贯穿共享错误、任务快照、事件和两端回执。核心统一阶段推进、终态和允许动作。沿用 attempt_id，按需增加可比较的顺序证据。
2. 命令与事件任意顺序均得到相同结果。文件已校验只表示传输结果，安装必须等待执行和落库。新 attempt 与已关闭任务隔离，快照不能复活已丢弃的旧任务。
3. 异常文件清理后禁用安装、取消、打开及普通重试。允许用户明确发起全新下载并重新校验。无官方清单的确认流程和官方摘要不符严格区分。
4. 在两端所有入口验证准备、未知长度、缓存检查、重新下载、真实百分比、验证、等待、失败及终态。不把 65%、75% 或整个安装完成当作初始占位。

## 实施验收清单

- [x] 使用同一组事件序列检查核心、真实 Tauri 错误序列化和 GPUI 队列。包含回执先到、迟到、重复、重排、丢帧、重同步、同应用重试与不同应用并发。
- [x] 列表、详情、应用卡片和首页状态一致。已知长度按实际字节，未知总量不伪造数值，失效缓存从零重新传输。文件达到 100% 后安装失败仍是失败。
- [x] tampered 无论到达顺序都不可继续现有文件操作。新下载重新验证，成功后不复用旧异常。取消请求和晚到普通错误不能冲掉校验失败。

## 边界与交付

使用核心事实和双壳契约测试，事件渲染与视图生命周期留在各壳。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

基线 f55ee5d5，f32fc241。用同一组下载/安装输入（临时 SQLite、本地 HTTP 包、坏/对 SHA）走真实 InstallerFacade：坏包两次得到 IntegrityMismatch、核心 Tampered 快照及空下载目录；一次新的正确下载确实重新校验并成功。定向 Core 7/7、desktop 下载 33/33。Tauri Hook 的丢帧 typed receipt、晚到进度、不可普通重试、取消不抹除校验失败在 Vitest 通过。
已提供 Tauri Rust IPC 序列化测试、GPUI AppStore+事件泵并发命令和无帧回执测试；等待集成的 Linux 编译与执行。原生窗口、两壳所有视图的同一完整时序矩阵及原生辅助技术未在此独立实现中验收。

集成候选 2bb3fee3：GPUI 实际事件泵和队列处理了抢先/迟到取消、完整性失败、重试的不同 attempt 及不同应用命令；包括 download_and_install_commands_keep_cancellation_and_tamper_separate、tampered_download_keeps_security_message_across_cancel_and_receipt。未将所有视图下的完整事件序列笼统标作已测。

补验（bb04899d 后）：原交付已通过 Tauri Rust 序列化、Linux GPUI 下载事件泵/队列和健康回执测试，Tauri JS 真 IPC listener 现在也实测无 ID/旧 attempt/已完成帧、不同应用交错及同 attempt 重复帧。Tauri Hook 真问题：同 tick 已看到摘要失败时，迟到普通错误/取消可能使后台提示与列表不一致；同步归约后列表、提示、忙碌状态一致，重开不重复通知。GPUI 以同一状态裁决迟到失败并验证应用卡片展示；对应 `integrity_failure_beats_late_cancel_and_ordinary_error_at_the_real_callback` 交集成复验。保持以真实命令状态而非预估百分比为准；未跑全套原生窗口。

续验：补齐 Tauri 活跃下载快照 IPC，通过现有 Core registry；先订阅实时事件，订阅后和页面再次可见读取一次快照。只接收仍在进行的匹配 attempt，以读取期间的实时事件为先；快照缺失/读取失败不代填状态。受控真实 IPC 测试同时验证补发摘要错误帧、淘汰退休命令、保护更新的实时安装帧，以及 IPC 不可用时照常接收直播进度。新增 Rust `download_snapshot_ipc_serializes_latest_typed_frame_flat_and_per_attempt` 待集成。独立 Tauri 单 worker 4 套 102/102（含两个 Hook、真实 IPC 模块以及 Demo 生命周期），tsc 通过。

Tauri 的实际快照 IPC 按匹配的活跃 attempt 序列化；前端订阅先立后读且实时更新优先。GPUI 真实回调在核验失败后接收迟到取消/普通错误保持校验失败，单项和整仓通过。应用重开后的下载续传及全部视图的同一事件矩阵没有在此关闭。

双端继续核验：同一命令的首段传输失败、后续从较低字节数重传，Tauri 原先停在首段高水位（80 而非 10）；修正后只在传输报错后允许重置。只收到文件已校验或无摘要已完成帧时，详情和任务行显示文件结果，仍以命令回执决定是否安装成功。Tauri 三套定向 Vitest 89/89；GPUI 快照归约回归 `command_receipt_owns_completion_across_verification_resync_and_retry` 补充已校验后迟到普通错误、下载帧组合，待集成复验。

ec3d74b3、82ac35f3：双端分开文件回执与操作结果；三种可见面（卡片、首页、列表/详情）不把文件传完等同于安装成功。11 条共用输入见 `tests/fixtures/card_task_phases.json`：Tauri HeroBanner、紧凑主按钮与任务行定向 27/27、tsc 通过；GPUI 卡片和首页共享 `InstallStatus::task_label`，运行 `card_and_featured_status_share_an_actual_byte_phase_and_inspect_terminal_failure` 交叉核对。遇拦截或失败点击既有卡片操作进入详情，不会自动重用旧文件。Linux eb352b45 的 Core 真实 SHA 错误清理、实际 Tauri IPC 错误与快照、GPUI 实际回调及不同 attempt 通过；取消、普通迟到错误不能冲掉 tampered。各层时序/场景测试不是同一个全链路原生录制。

b72b476c、941a73ac 的 GPUI 实际 task→card/首页步骤均通过，与 Tauri 使用完全相同 11 条输入、真进度及检查后操作；旧终态不可覆盖重试。定向既有证据含无总量、缓存坏后从零、安装失败的不同入口。

5e911482：同一份 `tests/fixtures/download_order.json` 的 16 步跨应用交错，包括迟到/重复、先回执、丢帧后快照及淘汰旧 attempt。Core 任务表和 Tauri Rust 命令实测 `interleaved_command_order_retains_the_correct_core_snapshot_and_ipc_rejection`，前端真实 IPC 事件订阅、快照过滤和重订阅（6/6）；GPUI 实际命令队列和事件泵 `interleaved_command_order_through_real_gpui_receipts_and_event_pump` 通过。前置 13 已验收。以上是共享时序的逐层实测，不是原生窗口端到端录制。
