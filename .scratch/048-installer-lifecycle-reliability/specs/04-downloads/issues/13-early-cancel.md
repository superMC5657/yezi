# Issue 13 · 让准备阶段的第一次取消生效

Status: resolved
Blocked by: none

[S04 · 下载取消、超时与完整性终态](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-08**。没有直接前置。直接后续为 [15](15-task-terminal.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

详情请求尚未结束时点击取消，界面已有任务，后端尚未 register，第一次取消被丢弃。

## 生产入口

- `installer/{engine.rs:504,download.rs:74,downloader_http.rs:73}`
- `crates/yezi-core/src/services/{installer_download.rs,installer_install.rs}`
- `apps/tauri/src/app/hooks/useDownloadTasks.ts:245`
- `apps/gpui/src/stores/app_store/install/queue.rs:441`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 把取消作用域提前到开始有关任务时，贯穿详情、选包、缓存校验和传输。已存在的审批、绑定和下载锁必须正确释放。注册和清理对应同一 attempt，避免重复注册重置取消信号。
2. 处理先于后端登记的取消请求。用户点击后到确认前保留正在取消状态，进入不可安全中断的系统阶段后撤销下载取消动作。仅请求取消不能把真实错误改成已取消。
3. 覆盖安装、更新、仅下载和批量入口。旧取消回复不能影响同应用重试，不影响其他应用。

## 实施验收清单

- [x] 本地 HTTP 用屏障暂停 Release、首个响应头、缓存校验、文件提交前等阶段，各只点击一次。可取消阶段收敛为下载取消，安装器调用次数为零。
- [x] 取消与最后一帧、校验失败、安装开始竞态，保留真实结果。每次结束后锁、任务登记和临时文件均可核对。
- [x] Tauri Hook 和 GPUI 队列分别运行延迟回执、连续重试、切换详情和跨应用并发，提交的 attempt 可追踪。

## 边界与交付

不增加对已开始的 dpkg 或其他系统安装进程的强制中止能力。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

基线 f55ee5d5，Linux，S04 实现 d5bd69be / f32fc241。背压 Release GET 的真实 HTTP 缩小为 9cc01b65；两个入口只点一次，临时 SQLite 无安装副作用、目录空、锁可重取。完整 staging 文件被真实文件系统发布屏障拦住后单次取消（7bce9b2a）；缓存 SHA 每块可取消、响应头/正文单次取消与晚取消保护也有覆盖。
独立 target：`cargo test --locked -p yezi-desktop --lib -- installer::download` 33 通过；Core 下载服务组 7 通过，另 `cancelling_real_release_request_releases_both_command_paths` 1 通过。两包 strict Clippy 均过。Tauri IPC 13 通过（52ed5863），验证跨应用、迟到取消与下一次尝试分别传入正确 ID。GPUI 真 AppStore/Tokio/事件泵取消与另一应用校验失败回归已写，待集成 Linux 无头验证；原生系统安装器启动后的竞争未验证。

集成候选 2bb3fee3：Linux 的真实 GPUI AppStore、队列和回执处理已通过。single_cancel_before_registration_is_delivered_to_the_attempt_and_waits_for_receipt 只点击一次，一直等待实际登记的接收端；download_and_install_commands_keep_cancellation_and_tamper_separate 和 download_store 的完整性测试通过。尚未将原生安装器已启动后的竞争、所有视图下的完整排列标作已测。

补验（bb04899d 后）：实际 Tauri IPC listener 在跨应用并发、同应用重试、后到旧回执/帧、重复进度之间，仅向 Hook 发出当前 attempt。完成后、无已登记尝试的帧不会进任务。Tauri 同 tick 重放校验失败→取消及迟到安装帧保持正确失败，结束后释放忙碌态；既有真实 HTTP 文件提交/缓存/Release 屏障及 Linux 2bb3fee3 GPUI 队列和事件泵证据保留。原生安装器边界不据此作全部通过。

续验：Linux 136c5230 的 Core Release 屏障和 GPUI 实际队列/事件泵并发、第一次取消及 retry/resync 通过。Tauri 真 IPC 和 Hook 用例覆盖切换详情、相邻重试、跨应用并发及对应 attempt。新增受控 system handoff 屏障的 `e2e_external_installer_cancellation_is_typed_and_keeps_record` 在下载完成后暂停外部夹具，查下载取消不再被接受、期间 app 锁存在、向导回执保持、退场后锁和临时文件都释放；待新集成候选运行，不代替真实宿主的 UAC。Tauri 同边界安装 progress 后撤掉取消，验证迟到 Verified 帧不能吞掉安装失败。

bb7c6b55 上共享安装器取消用例在隔离 handoff 的 Installing 状态暂停：按 attempt 和按应用的下载取消均不再接受，应用锁仍占用；向导的实际模拟退出被保留，结束后锁可再取、临时目录为空。此证据与末帧/摘要失败回归分别核对，不将替身当作真实系统 UAC。
