# Issue 07 · 按可见行构建收藏、关注和 Star 网格

Status: resolved
Priority: P1
Blocked by: 04
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

收藏页的收藏、关注和 Star 同步会预先建立整批卡片。按容器实际列数分行，仅为视口附近的行构建卡片，兼顾关注提醒和 Star 分页。

## Scope

涉及 `views/favorites/mod.rs`、`views/favorites/starred_feed/{mod,view,model}.rs`、`views/favorites/watch_releases_panel.rs` 和 `components/app_card.rs`。使用本组 Issue 04 的布局与测试入口，保持精选页短货架行为。

## Implementation Details

1. 保留筛选后有序 ID 与计数。使用实际内容区宽度和既有 `featured_grid_columns` 分列，延迟到对应可见行再创建卡片。把最后一行不足整列纳入高度与索引计算。
2. 列数变化时按首个可见应用定位，处理当前项移除和页面宽度变化。关注提醒区高度计入滚动范围。保留用户手动选签后不再自动切换的规则。
3. 仅活动的 Star 同步签消费触底事件。保留 Star 列表快照缓存顺序、四路图标世代、切换同步目标和登出时的私有快照清理。

## Acceptance Criteria

- [x] 按 S4 和既有 439/440、799/800 逻辑宽度断点验证列数、末行和目标卡片。构建上限按可见网格行与列数计算，不随累计页数增长。
- [x] 切换侧栏、移除收藏、关注提醒出现或清除、关键词及平台变化时，角标与卡片不串位，点击目标正确。
- [ ] 收藏与关注签不会续拉 Star 页。Star 同步触底仅请求一次，切账号及回包乱序时不呈现旧账号私有内容。

## Verification

复用网格断点测试，新增真实收藏路由的可见范围与账号隔离用例。运行 `cargo test -p yezi-gpui views::favorites`、`cargo test -p yezi-gpui featured_card_grid` 和 `cargo test -p yezi-gpui starred`。

## Comments

跨列数断点、末行补齐、目标点击、提醒高度与私有行清理通过。未对真实 Star 请求计数或模拟多个网络回包乱序。见[本轮实测和验证边界](../results.md)。
