# Android 02-03 · 验证内置 Kotlin 调用和命令权限

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-01](01-workspace.md)

## 交付

仅暴露系统版本与 ABI 的只读调用。定义设备信息不可用的结果，检查移动命令白名单、WebView 权限和构建资源。

## 验收

- [ ] 真机读取结果与系统一致。异常和超时不会阻塞启动。
- [ ] 合并后的 Manifest 只保留本步必要权限。APK 不含 Bun、叶子插件资源、插件命令或桌面更新器。

## Comments
