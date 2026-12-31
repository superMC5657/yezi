# Android 22-01 · 核对命令、页面与设置覆盖

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [21-03](../../android-21-client-update/issues/03-recover.md)

## 交付

从验收提交生成对照差异，回查所有新增和移除的入口。按功能标明核心测试、桌面结果、移动证据、平台限制和未完成工单。

## 验收

- [ ] 提取 Tauri 整个 `generate_handler!` 内的注册项，不限定模块前缀。与对照表按名称逐项比较，缺失、重复、多余或分类不符均需核实。再独立检查 GPUI 和无命令入口，缺证据或临时隐藏的功能不得视为已完成。
- [ ] 检查 APK 和依赖树，排除叶子插件、Bun、桌面安装器、扫描器和不必要权限。

## Comments
