# Issue 04 · 在真实 ViewShell 中验证并约束虚拟列表

Status: resolved
Priority: P1
Blocked by: 03
Spec: [GPUI-PERF-02 · 长列表、图片与缩放](../spec.md)

## Summary

独立的 `AppRowList` 已有 400 行固定高度测试。应在真实 `ViewShell` 下测量最新入库、分类详情和趋势的 `ListSizingBehavior::Infer`，确认嵌套布局没有扩大构建范围或抢占滚动。

## Scope

涉及 `components/app_card.rs`、`views/view_shell.rs`、`views/{latest.rs,categories/view.rs,trends/mod.rs}` 与 `test_support.rs`。为搜索、「我的应用」和收藏网格提供可复用的可见范围测试和分页入口。

## Implementation Details

1. 先挂载生产布局与固定数据，统计每次绘制请求的范围、实际构建次数、可见行与测量行。覆盖页面头部、页脚、真实侧栏宽度和外层滚动。已有实现达标时保留实现并补回归。
2. 若实测构建随总量增长，明确每页只由一个容器拥有纵向滚动。可让列表接管视口并适配外壳，或以外层视口计算范围和占位高度。统一滚动条、`NearBottomGate`、路由记忆及锚点定位的数据源。
3. 定义可复用边界断言。每次稳定绘制的构建上限为可见行数加两侧固定预取上限和固定测量开销，后两项由实际布局声明，不能随数据总量增长。分别记录初次测量和滚动后的单帧数据。

## Acceptance Criteria

- [x] S4 在每个真实页面比较 400 与 1,000 条已载入数据，首、中、尾及离页返回均满足边界。测试使用真实构建回调，能检测退化为全量构建的情况。
- [x] 滚动条能到最后一行，标题与尾部不遮挡内容。单次进入触底区只发一次 `ViewNearBottom`，追加数据后可再次触发，空态和在途请求不会循环加载。
- [x] 切换搜索态、路由、窗口宽度和 125% / 150% 缩放后位置可恢复或正确夹取。设置页锚点定位仍有效。

## Verification

保留原 `app_row_list_virtualizes_400_rows_and_only_renders_visible_subset` 测试，新增生产布局测试。运行 `cargo test -p yezi-gpui view_shell`、`cargo test -p yezi-gpui app_row_list` 及三个接入页测试。

## Comments

真实最新入库、分类详情、趋势的构建回调和离页重入通过。重入时以夹具补齐已载入页，保留分类返回大厅的策略。见[本轮实测和验证边界](../results.md)。
