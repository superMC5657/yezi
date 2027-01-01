# Android 13-02 · 发版提醒与已忽略列表

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [13-01](./01-tabs.md)

## 交付

首次进入关注页从本地版本判断提醒，只有手动检查才联网。提供启动或每日提醒、立即检查、版本说明、逐条忽略、查看已忽略和恢复。应用内状态由核心维护。

桌面行为参照 `get_watch_notifications`、`check_watched_updates`、`dismiss_watch_notification`、`get_dismissed_watch_notifications`、`restore_watch_notification`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 提醒行可读出项目和版本。忽略后能找到恢复入口，检查失败不显示为没有更新。
- [ ] 拒绝系统通知后应用内仍可检查和忽略版本，不产生虚假已通知状态。
- [ ] 同版本重复检查只保留一条提醒。忽略旧版本时到达的新版本仍然可见。
- [ ] 明确撤版时作废待处理及已读提醒，保留版本基线。冻结或隐藏的项目跳过检查。退出账号清理私有提醒，保留关注关系。
- [ ] 取消关注、失败重试、离线恢复和多次点击不会重复提示或误删提醒。

## Comments
