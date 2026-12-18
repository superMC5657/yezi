# Issue 23 · Tauri 备份、草稿、配额和偏好接入 Core

Status: ready-for-agent
Blocked by: 22

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [22](22-startup-and-platform-batch.md)。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）、[27](../../08-shared-models/issues/27-shared-domain-models-in-yezi-model.md)（S08）。

## 目标与复现输入

使 Tauri 备份、草稿校验、配额与偏好和 GPUI 使用相同规则。

## 生产入口

`apps/tauri/src/components/{DataBackupRow,OAuthAccountCard}.tsx`、`views/{pending/draftModel.ts,InstalledView.tsx,manage/manageModel.ts}`、`crates/yezi-core/src/services/`、Tauri 命令、注册表和 Demo。

## 实施范围

1. Tauri 通过门面暴露 `export_backup_to` 与 `validate_custom_draft`，复用核心导出与 `draft_field_errors`，移除 TS 拼包和重复校验。文件选择与提示保留在 UI。
2. `list_host_quotas` 用 01 门面，首屏用 22 快照，后续订阅事件显示余量与重置倒计时。已安装页增加「已隐藏」和取消隐藏，沿用 `CountBadge`。
3. 接通 `ui_prefs_get/set`，仅在目标缺失时迁移本地偏好，成功后再标记迁移完成。Demo 不依赖桌面存储。

## 实施验收清单

- [ ] 导出只需一次 IPC，验证可恢复、无令牌和私有偏好，取消及写入失败有反馈。双壳对照草稿正反例与迟到响应。
- [ ] 测试迁移重复执行、中断重试、已有新值、配额实时刷新、隐藏与恢复。检查 01 守卫、Web check 与双构建。

## 边界与交付

自更新由 25 单独交付。

## Comments
