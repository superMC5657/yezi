# Android 13-01 · 三个来源与未收录条目

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [12-03](../../android-12-detail/issues/03-files.md)

## 交付

扩展 03 的收藏页，支持标签、数量、筛选、空状态和详情返回。活动提醒可引导进入关注页，不能覆盖用户明确选择的标签。

桌面行为参照 `get_favorites`、`get_favorite_entries`、`add_favorite`、`toggle_favorite`、`watch_app`、`unwatch_app`、`get_watched_apps`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 三种来源的标签与 CountBadge 在大字号下均可触达，空态说明所属来源，详情返回恢复原列表位置。
- [ ] 无法查询已装应用时，三个列表与未收录条目可读，切换筛选不依赖本地包关联。
- [ ] 未收录仓库、已隐藏项目和后续转正分别按桌面契约显示。切页不会自动触发全量联网。
- [ ] 本地写入失败回滚，旧列表刷新不会撤销用户刚确认的变更。

## Comments
