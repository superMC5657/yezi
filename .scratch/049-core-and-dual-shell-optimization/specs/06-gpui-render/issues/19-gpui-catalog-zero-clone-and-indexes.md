# Issue 19 · 消除 5 大主视图 `render()` 全目录克隆与 `find_local_hit_status` O(N×M)

Status: ready-for-agent
Blocked by: 12, 14

[S06 · GPUI 目录索引、图像与离屏视图](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）。直接后续为 [21](21-gpui-offscreen-guards-resize-and-i18n.md)、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[24](../../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[28](../../08-shared-models/issues/28-dual-shell-virtualization-and-modal-caching.md)（S08）、[30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）。

## 目标与复现输入

1. `FeaturedView::render`（`views/featured/view.rs:12-31`）、`CategoriesView::render`（`views/categories/view.rs:18-25, 420-429`，甚至在单个分类详情内仍重算 12 个分类统计）、`LatestView::render`（`views/latest.rs:51-67, 316-329`）、`TrendsView::render`（`views/trends/mod.rs:647-653`）与 `FavoritesView::pools`/`maybe_hydrate_uncataloged`（`views/favorites/mod.rs:294-376`）在每次 `render()` 或 notify 中反复克隆整份目录 `Vec<AppSummary>` 并重建 `HashMap` / `HashSet`。
2. `stores/selectors.rs:280-306` 的 `find_local_hit_status` 为**每一行应用**新建一张 `HashMap<String, String>` 映射本地库别名，在标注目录/在线搜索/精选/趋势时产生 **O(N×M)** 堆分配。

## 生产入口

- `apps/gpui/src/stores/{catalog_store.rs,selectors.rs:280-390}`
- `apps/gpui/src/views/featured/view.rs:10-40`
- `apps/gpui/src/views/categories/view.rs:15-40, 415-440`
- `apps/gpui/src/views/latest.rs:50-75, 310-340`
- `apps/gpui/src/views/trends/mod.rs:640-660`
- `apps/gpui/src/views/favorites/mod.rs:65-95, 290-380`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `CatalogStore` 增加按修订号（`merged_revision` / `local_revision` / `platform_revision`）惰性构建与缓存的只读索引（使用 `OnceCell` / 修订号槽位，并在对应写入方法自动失效）：
   - `catalog_id_set() -> &HashSet<String>`
   - `local_alias_status() -> &HashMap<String, String>`（彻底替代 `find_local_hit_status` 逐行新建 Map）
   - `category_stats(selected_platforms)` 与 `platform_counts(...)`
2. 改造 `FeaturedView`、`CategoriesView`、`LatestView`、`TrendsView`、`FavoritesView`：
   - 改用 `store.catalog.merged_by_key()` 与上述缓存索引，在 `Viewport` 行构建器中按需读取行，消除每帧整表 `Vec<AppSummary>` 克隆；
   - `CategoriesView` 处于分类详情（`selected_cat.is_some()`）时只读取目标分类计数，不构建全部 12 分类预览列表；
   - `LatestView::compute_window_platform_counts` 仅遍历借用切片计数，不克隆 `AppSummary`；
   - `FavoritesView::pools` 复用 `merged_by_key()` 替代调用两次 `build_apps_by_id(catalog_apps)`，`maybe_hydrate_uncataloged` 仅在活跃视图且存在未水合键时按借用查找。

使用 14 发布的目录修订号驱动失效，本地筛选、平台和视图修订单独参与缓存键。业务归一化与排序复用核心规则。

## 实施验收清单

- [ ] 单测验证 `CatalogStore` 的 `catalog_id_set`、`local_alias_status`、`category_stats` 在同修订号下跨次调用命中缓存，目录/本地库/平台变更后立即失效重建。
- [ ] 单测验证 `annotate_is_cataloged` / `annotate_online_cataloged` 使用共享 `local_alias_status` 后行为与原实现完全等价。
- [ ] 代码核查 5 大视图 `render()` 不再调用全目录 `build_apps_by_id` 或每帧整表克隆 `full_merged_catalog_apps`；`cargo test --locked -p yezi-gpui` 全部通过。
- [ ] 目录提交、回滚、平台回填与筛选切换后，索引内容与逐条计算一致。

## 边界与交付

仅优化内存索引与借用/缓存策略，不改变任何视图的筛选、排序或展示结果。

## Comments
