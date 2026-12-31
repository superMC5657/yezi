# Android 02-01 · 建立独立移动工程

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-05](../../android-01-core/issues/05-regression.md)

## 交付

补充工作区与品牌 ADR，记录应用身份、系统版本和构建环境。创建 apps/mobile 的 React、Tauri 2 与 Android 工程，复用仓库品牌资源。

## 验收

- [ ] 移动端独立生成 ARM64 调试 APK，检查原生库和图标。
- [ ] 根 pnpm 脚本、Cargo 默认成员和桌面发布脚本仍指向两个桌面应用。无 Android SDK 的桌面环境仍可运行 `cargo test --locked --workspace`，移动壳的 Android 构建脚本、依赖及入口按目标隔离。

## Comments
