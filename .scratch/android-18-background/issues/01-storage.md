# Android 18-01 · 下载列表、导出目标与文件访问

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [17-04](../../android-17-management/issues/04-history.md)

## 交付

集中展示传输、核验、失败、取消、已完成及需要用户处理的动作。存储设置支持选择、更换和重置默认导出目录。用系统文档选择器取得授权，提供打开或分享已导出的副本的入口。私有安装文件与用户导出文件隔离。支持逐条移除已结束的任务记录和批量清除已结束记录，删除文件需要单独操作。

桌面行为参照 `download_progress_snapshot`、`cancel_download`、`select_folder`、`show_file_in_folder`。

## 验收

- [ ] 系统授权失效可重选。重名、空间不足和中途取消不会覆盖已有文件或删除其他任务文件。
- [ ] 清除历史时保留活动任务、待安装文件、系统会话和用户导出的文件。
- [ ] 失效任务仍可看失败原因并重试。通知和界面使用相同的尝试标识。

## Comments
