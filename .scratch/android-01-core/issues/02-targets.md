# Android 01-02 · 隔离目标依赖与宿主识别

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-01](01-baseline.md)

## 交付

调整 yezi-core 的目标依赖与测试特性，梳理 lib.rs、模型和服务导出。把桌面 InstallerHost 实现限制在桌面目标，移动目录通过 yezi-assets 取得宿主事实。

## 验收

- [ ] 按目标检查普通、构建和测试依赖，三项桌面包均不得进入 Android 树。
- [ ] Android 目标的 `TargetHost::current()`、`CatalogItem::current_platform_key()` 与 `get_native_identifiers()` 结论一致。混合平台样例只读 Android 包名，只有 Windows 文件名时返回空。桌面兼容架构和既有平台回退用例通过。

## Comments
