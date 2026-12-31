# Android 01-01 · 记录桌面基线与 Android 工具链

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 无

## 交付

在同一提交上运行本步列出的桌面检查，保存两壳默认特性、独立构建结果及已有失败。列出 Rust 目标、NDK 版本、目标 API、SQLite 和 TLS 传递依赖。

## 验收

- [ ] 在独立进程中配置 NDK，记录 ARM64 首次编译结果与第一个失败点。
- [ ] 基线区分现有失败与新失败，普通桌面命令不依赖 Android 环境变量。

## Comments
