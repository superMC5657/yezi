# Android 12-01 · 详情元数据、图标和相似推荐

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [11-03](../../android-11-discovery/issues/03-trends.md)

## 交付

补齐基础详情、确认图标批量回填、图标来源轮换和恢复、相似项目理由与最近浏览。保留已验证与本地收录标记优先级。

桌面行为参照 `get_app_details`、`get_similar_apps`、`get_cached_app_details_batch`、`get_confirmed_icons_batch`、`record_app_view`、`get_recently_viewed_apps`、`get_or_fetch_icon`、`cycle_app_icon`、`restore_or_fetch_icon_cycle`。

## 验收

- [ ] 断网命中缓存时可展示图标和相似项目，图标失效有回退。无相关证据时不补无关项目。
- [ ] 同一详情重建不重复记录浏览。快速跨项目跳转不把旧图标或推荐附到新项目。

## Comments
