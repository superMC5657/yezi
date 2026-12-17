# Issue 33 · 统一错误原因与操作摘要，消除重复前缀

Status: ready-for-agent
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

- [ ] 同一个错误经过 Tauri 命令序列化、前端客户端、详情、后台 Toast 和 GPUI 真实回调，均最多一层摘要，下载、升级、安装和批量的动作名正确。
- [ ] 普通错误中含“取消纳管”“中止”“1602”仍为失败。注入来源明确的下载、授权、向导取消回执并分别核对显示，拒绝授权仍为失败。
- [ ] 校验无清单确认令牌仍可被程序使用，标题、正文、Toast 和日志均不泄漏令牌。

## 边界与交付

不依赖正则批量剥除第三方安装器的自然语言错误前缀。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
