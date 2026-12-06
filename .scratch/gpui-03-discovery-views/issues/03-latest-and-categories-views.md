# Issue 03: 最新入库（`LatestView`）与分类浏览（`CategoriesView`）视图

Status: ready-for-agent
Blocked by: gpui-02/06

## Summary

迁移 `gpui-baseline:src/views/LatestView.tsx` 与 `src/views/CategoriesView.tsx`，完整保留最新入库时间窗（7d / 30d / 90d）与 10 大功能分类大厅/子页的全部交互，并 100% 延续 `.scratch/view-counts-and-filter-consistency` 确立的后端 `allowedIds` 预过滤分页、`matched_ids` 侧栏平台分布上报、首帧精确标题角标与滚动+按钮双分页机制。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/views/latest.rs`（新建）
  - `crates/yezi-gpui/src/views/categories.rs`（新建）
  - `crates/yezi-gpui/src/views/mod.rs`、`crates/yezi-gpui/src/shell/main_shell.rs`
- Do not modify:
  - `crates/yezi-core/**`（缺口仅以附加式 API + 单测补齐，不改变既有语义，并在 PR 描述列出）

## Implementation Details

1. **最新入库视图（`latest.rs`，对标 ADR-0021）**：
   - 顶栏标题 + `<CountBadge value={total_count}>`（仅在 `!loading && error.is_none() && total_count.is_some()` 渲染，防首帧闪 0），右侧放置 `SegmentedControl` 切换 `7d` / `30d` / `90d` 时间窗；
   - 计算当前 `selected_platforms` 允许的规范 ID 集合 `allowed_ids`（空选择时必须传 `Some(vec![])` 而非 `None`！），调用 `yezi_core::services::catalog::get_latest_catalog_apps(window, page, 20, Some(allowed_ids))`；
   - 消费回包 `FeedPage { items, total, has_more, matched_ids }`：
     - 利用 `matched_ids` 对照 `CatalogStore.full_merged_catalog_apps` 零网络计算当前时间窗全平台分布并上报侧栏；
     - 精确分流两类空态：`matched_ids.is_empty()` 展示时间窗无新应用引导（附快捷切换 30 天 / 90 天 / 浏览分类按钮）；`!matched_ids.is_empty() && total == 0` 展示 `FilterEmptyState`（含重置平台筛选）；
   - 分页增强：滚动接近底部自动加载下一页，同时在 `has_more && !loading && error.is_none()` 时渲染显式「加载更多」按钮；列表使用 `AppRowList`。
2. **分类浏览视图（`categories.rs`）**：
   - **分类大厅态（`selected_category == None`）**：
     - 基于 `CatalogStore.catalog_platform_filtered_apps` 实时统计 10 个官方功能分类（与 `CONTEXT.md` 分类表一致）的应用数与代表性前 3~4 个应用缩略图标；
     - 每张分类卡显示分类图标、本地化名称与叙述计数（`{{count}} 款可用`），点击进入子分类；大厅态侧栏平台分布上报 `None`（显示全库分布）；
     - 大厅布局对标基线 `components-categories.css`（12 栅格，容器 `< 800px` 与 `< 440px` 两档收窄）；
   - **子分类详情态（`selected_category == Some(cat)`）**：
     - 顶部返回大厅按钮 + 分类标题 + 精确总数 `<CountBadge>`（首帧即取该分类在当前平台筛选下的总数 `current_category_count`，与后端 `res.total` 一致，不闪 `0`、不随滚动 `20 -> 40 -> 53` 跳变）；
     - 调用 `get_category_apps(cat, page, 20, Some(allowed_ids))`，以 `matched_ids` 上报该分类在全库下的平台分布至侧栏；返回大厅或离开视图恢复 `None`；
     - 底部同样提供滚动加载 + 显式「加载更多」按钮及空态分流。

## Acceptance Criteria

- [ ] 单元测试与 GPUI headless 测试覆盖：
  - 最新入库在 7d/30d/90d 与任意平台子集下，标题 `CountBadge` === `res.total`，`selected_platforms = ∅` 时向后端传 `Some(vec![])` 且渲染 `FilterEmptyState`；
  - 分类大厅卡片显示 `N 款可用` 时，点入子页首帧标题 `CountBadge` 即显示 `N`（不截断为每页 20）；
  - 离开最新入库或退出子分类后，侧栏平台分布计数恢复为全库分布。
- [ ] `parity-ledger.md` 中本 Issue 负责的视图/组件行与 TS 测试行已更新为 `done`（记录所对标的 `main` 提交 SHA）。
- [ ] `cargo test -p yezi-gpui` 全部通过。
