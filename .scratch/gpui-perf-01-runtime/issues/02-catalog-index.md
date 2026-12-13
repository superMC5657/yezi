# Issue 02 · 复用合并目录索引与「我的应用」平台投影

Status: ready-for-agent
Priority: P0
Blocked by: 01
Spec: [GPUI-PERF-01 · 后台更新与局部重绘](../spec.md)

## Summary

「我的应用」的 `InstalledView::render` 同时调用 `filtered_installed_apps` 和 `filtered_updates`，再复制 `full_merged_catalog_apps` 并调用 `build_catalog_lookup`。侧栏与 `report_counts_if_needed` 也会独立建表。将这些读取统一到可复用的目录定位和平台投影上。

## Scope

主要涉及 `stores/catalog_store.rs`、`stores/selectors.rs`、`stores/app_store/{queries,catalog,platform,startup}.rs`、`views/installed/{mod,manage_model,installed_row}.rs`、`shell/sidebar.rs` 及对应测试。仅管理前端派生数据。

## Implementation Details

1. 以规范应用标识定位合并目录中的行，优先保存位置或共享引用。保持同键首项优先及现有回退顺序，禁止每个选择器再复制完整应用概要。
2. 明确成员变化与内容变化。启动、重排、同长度替换、清单同步、本地库与规则变更、数据导入均须更新索引。图标补丁读取最新内容，不使成员索引失效。
3. 已安装平台投影共享目录、已安装应用、已水合详情与宿主平台输入。平台回填、确认 Other 和选择变化只更新受影响的派生值。页内筛选签的分布与侧栏全局统计保留各自作用域。
4. 用现有选择器作为对照验证结果。移除展示阶段的全量克隆、重复建表以及为统计平台而临时组装的空壳应用概要。

## Acceptance Criteria

- [x] S1 预热后同时读取侧栏、筛选签并绘制「我的应用」10 次，目录索引和已安装平台投影重建次数均为 0。纯进度与图标补丁同样不重建成员索引。
- [x] 用同长度不同顺序、同 ID 不同平台、跨托管源同名仓库替换夹具，读取不会错配应用、越界或显示旧图标。
- [x] 空平台选择、加载中、确认 Other、隐藏、锁定、页内搜索与未水合应用的计数和「全部更新」目标与原选择器一致。

## Verification

在 `stores/tests.rs`、`views/installed/manage_model.rs` 添加对照与重建次数断言。运行 `cargo test -p yezi-gpui stores::tests` 及 `cargo test -p yezi-gpui views::installed`。

## Comments

`stores::tests` 20 项通过，`views::installed` 7 项通过。另以 `YEZI_FRAME_TRACE=1` 单线程运行 `runtime_scenarios`，3 项通过。S1 预热后绘制 10 次，目录索引与已安装平台投影分别从 50、40 次重建降至 0、0 次。同长度乱序替换时分别从 10、8 次降至 1、1 次。图标与进度补丁未触发重建，详情回填后仅更新对应平台。空选择、隐藏与锁定规则、加载中和确认 Other、页内搜索及未水合应用已通过对照与行为测试。见[同机基线与复现命令](../results.md)。
