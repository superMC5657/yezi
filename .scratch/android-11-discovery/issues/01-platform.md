# Android 11-01 · 平台面板、分类与最新

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [10-03](../../android-10-account/issues/03-actions.md)

## 交付

实现五平台、全部、清空和分类总览及分类详情。最新覆盖桌面所有入库时间档和最近更新，分别按入库日期与发布日期、星数和排序方向分页。时间窗口沿用核心定义。

桌面行为参照 `get_category_apps`、`get_latest_catalog_apps`、`get_platforms_lite`、`get_platforms_lite_batch`。

## 验收

- [ ] 对照桌面验证跨日边界、未知发布日期、本地库、同日并列、数量和空选择。
- [ ] 延迟的平台补探不能串页或影响当前平台计数。非 Android 项目仍能查看、收藏和分享。

## Comments
