# Android 17-04 · 卸载记录与受控文件清理

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [17-03](./03-batch.md)

## 交付

记录经叶子发起的系统卸载和结果，支持历史分页、取消及失败详情。仅允许查看与清理叶子自己持有的非活动下载副本，列明大小并确认。

桌面行为参照 `uninstall_app`、`uninstall_history_page`。

## 验收

- [ ] 卸载取消不写成功，结果待确认时保留原关联。没有权限不能判断其他应用私有残留。
- [ ] 清理不影响其他应用、用户导出文件、进行中的任务、收藏或共享资源。

## Comments
