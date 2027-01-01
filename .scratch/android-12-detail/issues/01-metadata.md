# Android 12-01 · 详情元数据、图标和相似推荐

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-03](../../android-11-discovery/issues/03-trends.md)

## 交付

补齐基础详情、确认图标批量回填、图标来源轮换和恢复、相似项目理由与最近浏览。保留已验证与本地收录标记优先级。

桌面行为参照 `get_app_details`、`get_similar_apps`、`get_cached_app_details_batch`、`get_confirmed_icons_batch`、`record_app_view`、`get_recently_viewed_apps`、`get_or_fetch_icon`、`cycle_app_icon`、`restore_or_fetch_icon_cycle`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [ ] 图标缺失或回填时名称与主操作保持对齐。长仓库名、来源和已验证或本地标记在大字号下不互相覆盖。
- [ ] 缺少设备 ABI 或 APK 扩展时仍显示元数据、相似推荐与最近浏览。
- [ ] 断网命中缓存时可展示图标和相似项目，图标失效有回退。无相关证据时不补无关项目。
- [ ] 同一详情重建不重复记录浏览。快速跨项目跳转不把旧图标或推荐附到新项目。

## Comments
