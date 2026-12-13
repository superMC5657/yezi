# Issue 05 · 按视口构建本地与在线搜索结果

Status: resolved
Priority: P1
Blocked by: 04
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

`SearchResultsView` 对已展开的本地结果构造全部卡片，`render_online_section` 同样遍历所有已加载的在线结果。随着用户翻页，两段结果都要保持按视口构建。

## Scope

涉及 `views/search/{mod,online_section,search_controller}.rs`、`stores/app_store/queries.rs` 的搜索派生读取和本组 Issue 04 的滚动适配。沿用现有搜索列表缓存、请求世代及单仓富卡派生缓存。

## Implementation Details

1. 将查询、平台、结果页与正文变更作为搜索投影输入。合并一次后同时得到未过滤数量、过滤后索引与去重统计，避免重复扫描本地结果或为屏幕外行创建 `AppCard`。
2. 本地结果、加载更多按钮、在线分节、错误提示和空态共享同一个纵向视口。按分节和规范应用标识定位行，保留开源平替提示、移入收录与详情操作。
3. 保留本地展开批次、在线搜索显式触发、在途保护及触底冷却。切词时重置旧位置和本地展示范围，拒绝迟到结果。图标预热限于视口附近，滚动本身不触发额外在线搜索。

## Acceptance Criteria

- [x] 按 S4 分别测试本地长列表、在线长列表及二者同时存在，卡片构建量满足本组 Issue 04 定义的上限，分节边界无跳行，最后一项与重试按钮可达。
- [x] 手动加载更多与触底同时发生时没有重复页。切词、清空、登录变化、缓存命中、旧响应迟到和平台全不选时显示与计数正确。
- [ ] 本地与在线结果含同一 ID 时保留各分节展示语义，侧栏平台计数去重。详情和移入收录命中正确应用。

## Verification

在 `views/search/mod.rs` 的已有隔离夹具中增加滚动与请求次数断言。运行 `cargo test -p yezi-gpui views::search` 和 `cargo test -p yezi-gpui search_store`。

## Comments

三种分节、在线重试按钮、手动翻页后触底、平台计数与迟到页通过。没有提交真实的移入收录操作。见[本轮实测和验证边界](../results.md)。
