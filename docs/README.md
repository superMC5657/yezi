# YeZi 开发文档

先读 [领域词汇与核心契约](../CONTEXT.md) 了解业务边界。跨端改动还需查阅 [双端架构与分层约定](adr/0037-unified-core-workspace-and-layered-crates.md)。

## 开发指南

- [Android ARM64 核心构建](guides/android-core.md) 说明隔离 NDK 工具链、检查依赖与验证最终 ELF 的步骤。
- [Android 移动壳](guides/android-shell.md) 说明隔离测试包、设备启动、命令权限和离线恢复验证。
- [TypeScript 插件开发](guides/plugin-sdk.md) 介绍本地模板、AI 对话提供方、OpenAI 兼容服务设置、授权上下文、调试、测试、可重复打包和随附插件发行校验。
- [插件市场本机审核](guides/plugin-market.md) 说明签名演练、发布者与 ID 归属、密钥轮换和撤销。
- [Release 构建资产匹配与样本回放](guides/release-asset-matching.md) 说明文件名解析、同版证据、六种宿主的推荐和离线样本更新。
- [插件信任与宿主生命周期](adr/0042-plugin-trust.md) 说明本地代码、正文授权和故障回收的边界。
- [本机签名插件市场](adr/0043-plugin-market.md) 规定联调来源、累计撤销和官方更新的边界。
- [核心事件的所有权与滞后恢复](adr/0041-core-event-ownership.md) 说明两端共用的事件契约、架构守卫和本地基准。
- [GPUI 的 Windows 构建](guides/gpui-build.md) 说明如何选择发布配置、核验离线清单和打包预览版。
- [卸载、残留与恢复](guides/uninstall.md) 说明双端的单文件管理、用户 PATH、卸载与恢复。外部程序的授权例外见 [ADR-0039](adr/0039-external-single-file-consent.md)。
- [页面布局](guides/layout.md) 规定双端共用的内容宽度、边距、卡片列数与弹窗尺寸，以及界面缩放如何换算。
- [数量显示](guides/count-display.md) 规定 Tauri 和 GPUI 如何展示计数。
- [界面外观](adr/0040-neutral-flat-interface.md) 规定双端共用的层级、圆角、列表、页面标题与操作反馈规则。
- [日志](guides/logging.md) 说明日志级别、模块标签和输出规则。

## 共享资源

| 用途 | 路径 | 设计决策 |
| --- | --- | --- |
| 品牌 SVG 与平台图标 | [assets/brand](../assets/brand/) | [ADR-0032](adr/0032-single-scheme-sprout-brand-icon.md) |
| 种子清单兜底 | [assets/data/catalog.json](../assets/data/catalog.json) | [ADR-0009](adr/0009-catalog-manifest-repository-decoupling.md) |
| 产品默认配置 | [config/yezi.toml](../config/yezi.toml) | [ADR-0034](adr/0034-unified-config-layering-and-compile-locks.md) |

## 工程协作

- [架构决策记录](adr/)
- [Agent 工作规范](../AGENTS.md) · [领域文档](agents/domain.md) · [任务管理](agents/issue-tracker.md) · [分诊标签](agents/triage-labels.md)
