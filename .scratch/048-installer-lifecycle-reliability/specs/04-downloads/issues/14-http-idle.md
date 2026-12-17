# Issue 14 · 为响应头等待补齐空闲超时

Status: resolved
Blocked by: none

[S04 · 下载取消、超时与完整性终态](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-09**。没有直接前置。直接后续为 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)、[36](../../10-native/issues/36-windows-native.md)、[37](../../10-native/issues/37-mac-native.md)、[38](../../10-native/issues/38-linux-formats.md)。

## 目标与复现输入

本地服务收到请求但不发送响应头，经过原分块超时时间仍未失败，直到手动取消。系统安装长等待部分由 04 补充。

## 生产入口

- `installer/{downloader_http.rs:258,downloader_http.rs:568,downloader_progress.rs:202}`
- `config/yezi.toml`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在发送请求至收到响应头之间建立可取消的超时边界，沿用已有网络配置语义。连接、请求、响应体阶段报告可区分的原因，保留代理失效重探。
2. 不要增加覆盖整个下载过程的固定短总时限。不静默切换下载通道。超时和取消时清理任务登记、临时文件和连接资源。

## 实施验收清单

- [x] 使用本地 HTTP 可控屏障覆盖连接后无响应、延迟后成功、拒绝连接、卡在响应体、持续慢速出块和重定向。使用测试配置控制时长，避免易波动的精确秒数断言。
- [x] 无头响应能自行进入失败，主动取消能及时进入取消，正常慢速大文件不会被误杀。重试成功后不残留旧状态。
- [x] 通过 Core 的仅下载和安装两条入口验证失败快照、两端提示及未调用安装器。

## 边界与交付

网络等待与系统安装等待使用不同策略。完整覆盖 P2-09 还需 04 的进程证据。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

基线 f55ee5d5；d5bd69be / f32fc241。独立 Linux target 运行 `cargo test --locked -p yezi-desktop --lib -- installer::download`（33 通过）、`cargo test --locked -p yezi-core --lib -- services::installer_`（7 通过）。环回 TCP 已读请求而无头、延迟头成功、连续慢速小块、重定向、正文停顿、拒连使用真实请求；“无头超时”靠测试时钟而非等待生产超时。失败不覆盖已有文件，临时文件清理。
Core 的仅下载和安装都实测：取消 → Cancelled；等待响应头超时 → Error；无文件、无已安装记录。两壳的规范化提示与同一次超时后的成功重试尚需合并验收，本条不冒充原生通过。

补验：真实同一监听地址、相同 Release、相同下载路径、同一个 InstallerFacade，安装尝试 34 等响应头超时；仅下载重试 35 实收 1 MiB，校验摘要、磁盘内容、Verified 快照和新 attempt 均正确，未写入安装记录，迟到取消 34 返回 false。独立 Core 定向通过 1/1；由重定向延迟发头、持续慢速发送 2.5 MiB（总体时长超过单次空闲期限）、后续响应体停顿仍保留旧完整文件的 Linux desktop 下载组通过 33/33。Tauri 安装 Hook 的两条超时原因、Toast、新下载成功回执都通过（全组 59/59；tsc 通过）。GPUI 对应生产队列回调测试 `header_timeout_feedback_in_both_command_paths_yields_to_a_fresh_download` 待集成运行；未将该行计作完成。

集成候选 2bb3fee3：Linux 真实 GPUI 队列的 header_timeout_feedback_in_both_command_paths_yields_to_a_fresh_download 通过；之前待验的两壳超时提示已复核。Core 的两个成功/失败入口及无安装记录由本地 HTTP、临时 SQLite 的服务测试复核，桌面下载测试通过。此项是开发端闭环，非 S10 原生安装授权证据。
