# Android 11-01 · 平台面板、分类与最新

Status: needs-triage

[本步规格](../spec.md) · [功能对照](../../android-client/coverage.md) · 前置 [10-03](../../android-10-account/issues/03-actions.md)

## 交付

实现五平台、全部、清空和分类总览及分类详情。最新覆盖桌面所有入库时间档和最近更新，分别按入库日期与发布日期、星数和排序方向分页。时间窗口沿用核心定义。

桌面行为参照 `get_category_apps`、`get_latest_catalog_apps`、`get_platforms_lite`、`get_platforms_lite_batch`。

界面验收遵循[本步移动界面](../spec.md#移动界面)，证据按[功能对照表](../../android-client/coverage.md#移动界面证据)记录。

## 验收

- [x] 窄屏切换多平台和分类后能读出当前筛选并清除。空选择与无匹配项提示不同，分类数量使用 CountBadge。
- [x] 模拟 iOS 默认选 iOS，切 Android、全部和空选择后返回保持选择，不能因此启用安装。
- [x] 对照桌面验证跨日边界、未知发布日期、本地库、同日并列、数量和空选择。
- [ ] 延迟的平台补探不能串页或影响当前平台计数。非 Android 项目仍能查看、收藏和分享。

## Comments

### 2027-01-01 · Android 11 本地开发验证

按原票分诊并实现，基线 `d76de07c`，产品 `715ced90`。桌面 `get_category_apps`、`get_latest_catalog_apps`、`get_platforms_lite` 与 `get_platforms_lite_batch` 的规则由核心 `discover`、`category_overview` 和平台补查提供，移动端通过 `browse_apps`、`browse_categories`、`app_platforms` 调用。

1. **通过。** 当前分类、平台、排序和时间档写在筛选按钮上，并有「清除条件」。空选择提示选择平台，无匹配提示调整条件，只因平台筛选为空时可一键显示全部平台。各处数量均为 CountBadge。[截图](../evidence/visual.md)含 320 像素宽的中英文大字号。
2. **通过（宿主模拟）。** 三组场景都以运行平台为首次筛选，改选后经返回和重载保持。能力快照不随筛选变化。没有 iOS 设备证据。
3. **通过。** 核心用例把四个时间档与桌面列表逐项对比，覆盖跨日边界、未来一天、未知日期、本地库条目和同日并列。空时间档按 [ADR-0021](../../../docs/adr/0021-latest-catalog-new-arrivals-view-and-reverse-sort.md) 引导到更宽时间档或分类。
4. **部分通过，分享未执行，故不勾选。** 补查按仓库合并，每批至多 20 项，迟到结果只更新自己的行，未知项不计数。非 Android 项目可查看和收藏。分享属于 19，接通后在 19 复验。

[提交与规格差别](../evidence/README.md) · [测试](../evidence/tests.md) · [设备](../evidence/device.md) · [截图](../evidence/visual.md)。

### 2027-01-02 · Android 11 两轮评审

基线 `d76de07c`，最终产品 `a9b7d5af`。两轮发现全部修复，检查和设备流程在最终产品上重跑。各条最终结论：

1. **通过。** 分类和平台数量由核心统一计算，平台数量计入所选分类，补查到的平台也计入。数据就绪前不显示数量。
2. **通过（宿主模拟）。** 没有 iOS 设备证据。
3. **通过。** 「最近更新」写明几天前更新，入库时间档不显示日期。
4. **部分通过，不勾选。** 迟到的补查不改变其他页和平台数量。本地、在线和趋势列表都标注「平台未确认」，补查失败可重试。分享待 [19-03](../../android-19-share/issues/03-badge.md) 复验。

[评审记录](../evidence/review/README.md) · [测试](../evidence/review/tests.txt) · [设备](../evidence/review/device.md) · [截图](../evidence/review/visual.md)。
