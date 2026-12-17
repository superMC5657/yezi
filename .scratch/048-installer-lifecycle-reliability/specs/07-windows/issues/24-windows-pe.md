# Issue 24 · Windows 下载后重新核对安装器与便携布局

Status: ready-for-agent
Blocked by: none

[S07 · Windows 安装器与便携版](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-05**。没有直接前置。直接后续为 [25](25-windows-portable.md)、[26](26-windows-system-install.md)、[36](../../10-native/issues/36-windows-native.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)。

## 目标与复现输入

系统安装版只剩 Foo.exe。下载前为 setup_exe，嗅探后为无安装器签名的 CUI，仍进入 ExternalInstaller 通用执行分支。

## 生产入口

- `installer/{plan.rs:858,plan.rs:1035,plan.rs:1160,plan.rs:1346,engine.rs:1746,platform/windows.rs:290,pe_sniff.rs}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在内容嗅探后使用最终资产类型重验原安装布局。系统安装更新不能将明确的裸程序当作安装器执行。
2. 保留用户明确发起的正常便携安装以及已经绑定的单文件原位更新。自动更新不能静默改变作用域或旁路创建副本。
3. 让两端识别格式不兼容并返回可选资产或仅下载，不把不兼容视为取消。

## 实施验收清单

- [ ] 通过本地 Release、下载和真实 PE 嗅探进入计划及执行。错误组合的子进程调用次数为零，旧程序和记录不变。
- [ ] Windows GUI Setup、NSIS、Inno、MSI、MSIX 和正确布局的 CUI 各有正例。覆盖自动与显式选包。
- [ ] 记录计划最终策略及文件效果，不能只断言嗅探枚举正确。

## 边界与交付

不因无法识别所有安装器而拒绝正常的交互安装向导。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
