# Android 20 · 用户数据备份、恢复与诊断

[总规格](../android-client/spec.md) · 前置 [19](../android-19-share/spec.md) · [下一步 21](../android-21-client-update/spec.md)

**交付目标**　用户可在手机和桌面之间迁移允许共享的数据，导出脱敏日志排查问题。

## 用户路径与行为约定

通过[系统文档选择器](https://developer.android.com/training/data-storage/shared/documents)读写用户指定的单个文件。沿用 userdata 的 version 1 格式、应用标识校验、设置白名单和合并策略。桌面目录、扫描路径、开机自启和 Android 本地 URI 不跨设备生效。已安装记录仅供导出参考，导入不创建安装关系或触发安装。

先预检并展示影响，用户确认后在主事务合入收藏、关注与可迁移设置，再逐条恢复自维护条目。主事务失败整体回滚，草稿部分失败可定位并重试。备份和日志是独立操作，任何一种都不自动上传。

## 移动平台边界

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，备份按核心白名单迁移业务数据。设备授权、私有路径、任务句柄和运行能力不能跨端恢复。

## 移动界面

按 [ADR-0040 移动端](../../docs/adr/0040-neutral-flat-interface.md#移动端)，数据页按备份、恢复与诊断分组。确认前展示影响范围，完成后显示实际结果和可恢复的失败项。

## 实施工单

- [01 · 版本化备份导出](issues/01-export.md)
- [02 · 预检、合并与失败恢复](issues/02-import.md)
- [03 · 日志导出与数据说明](issues/03-diagnostics.md)

## 跨端验收

用同一组样本执行桌面到 Android、Android 到两桌面和手机重装恢复。比较可迁移字段、跳过原因、失败条目与界面重载后的实际状态。

[components/DataBackupRow.tsx](../../apps/tauri/src/components/DataBackupRow.tsx) · [settings/data_backup.rs](../../apps/gpui/src/views/settings/data_backup.rs) · [userdata/mod.rs](../../crates/yezi-core/src/userdata/mod.rs) · [guides/logging.md](../../docs/guides/logging.md)
