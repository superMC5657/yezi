# Issue 19 · 消除 5 大主视图 `render()` 全目录克隆与 `find_local_hit_status` O(N×M)

Status: resolved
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

- [x] 单测验证 `CatalogStore` 的 `catalog_id_set`、`local_alias_status`、`category_stats` 在同修订号下跨次调用命中缓存，目录/本地库/平台变更后立即失效重建。
- [x] 单测验证 `annotate_is_cataloged` / `annotate_online_cataloged` 使用共享 `local_alias_status` 后行为与原实现完全等价。
- [x] 代码核查 5 大视图 `render()` 不再调用全目录 `build_apps_by_id` 或每帧整表克隆 `full_merged_catalog_apps`；`cargo test --locked -p yezi-gpui` 全部通过。
- [x] 目录提交、回滚、平台回填与筛选切换后，索引内容与逐条计算一致。

## 边界与交付

仅优化内存索引与借用/缓存策略，不改变任何视图的筛选、排序或展示结果。

## Comments

### 实施与验收 · Dot Linux

- 输入 `0e62299c0679ecffac2fb8acdafbaa2fdca41702`。目录分开维护原始目录、合并目录、显式本地库、在线叠加别名与趋势索引；提交后按相关修订失效。已知/未知平台与重复键均保留原匹配顺序。分类大厅按修订缓存位置与预览，详情只取本分类计数，不生成大厅预览。精选、分类、最新、趋势与收藏的卡片只在可视行读取当前摘要；最新的平台统计保留重复原始行。收藏/关注不因无关通知重建，远端水合只请求缺失键。
- 同源抽取的无 UI 计数（1,000 目录应用 / 250 本地条目）：在线本地状态表构建 1,000→冷 1/热 0，本地输入行访问 250,000→250/0，摘要克隆 1,250→1,000（保留应返回的 1,000 行）。收藏/关注、分类预览、最新窗口计数、精选查表这四段的摘要克隆分别为 2,500 / 1,000 / 250 / 2,000→0，不等于可视行零克隆。400/1,000 两档的别名前缀、优先级、分类排序、空选择与 Other 等价。
- 冻结候选：22 文件 SHA-256 清单 `e7ebab258c2107f33e160fdcf456768580245b8bda778a536048a90256e38dc8`。GPUI 全量 462 通过、0 失败，3 条仓库原有的手动帧负载为 ignored，另只按 Dot 规则过滤 3 条单实例 socket 用例。缓存命中/失效、重复 key 回填、在线别名三项定向通过；真实 SQLite 写失败保持旧缓存，解除失败后重试刷新。精选 11、分类 2、最新 3、趋势 10、收藏 11 个视图用例实际通过，另有真实 Favorites viewport 用例。格式、GPUI all-target 检查通过；相对 12 签收树的纯候选 strict 仍原样报告两处旧 lint。叠加独立 12 勘误 `2248d222`（及此前独立测试 lint `b5321817`）后，格式与 GPUI strict Clippy 均通过；未把两处修正混入本票。
- 同一 GPUI TestPlatform 夹具，1280×860，90 次强制实际绘制，400 与 1,000 应用；对照与候选分别为 `b250996c…` 与 `7d9463ce…`。每帧构建 15–18 行，首行实际从 0 移至 377 或 965。滚动并追加等价 `AppStore.notify` 时，90 次采样的全目录行 map 180→0，整目录摘要克隆 72,180→0 / 180,180→0，候选热身后 Pools 重建 0。无额外通知的对照本来就是 0 次重建，未把这条路径算成收益。首版测试夹具未显式刷新导致未观测到真实行，保留失败记录；对照/候选均补相同刷新后才采样。

- 三轮前后交错（中间轮反序），采样进程共 24 个；每侧每场景累计 270 帧，第一轮与另一编译任务重叠，逐样本标记。下表只列无共享构建干扰的完整第 3 轮，不把混合负载的时钟差外推。表内单位 ms、s 和 MiB；CPU 为整个单次测试进程的 user + system，RSS 为该进程峰值。

| 负载 | 绘制 p50 / p95，旧→新 | >16.7 ms，旧→新 | CPU，旧→新 | 峰值 RSS，旧→新 |
|---|---:|---:|---:|---:|
| 滚动 400 | 104.5 / 128.2 → 86.7 / 115.9 | 90/90 → 90/90 | 9.63 → 8.65 | 81.5 → 81.5 |
| 滚动 1000 | 126.7 / 156.9 → 118.8 / 133.6 | 90/90 → 90/90 | 11.95 → 10.84 | 85.4 → 83.9 |
| 滚动 + 无关通知 400 | 149.6 / 175.5 → 118.5 / 156.4 | 90/90 → 90/90 | 13.78 → 11.71 | 82.5 → 81.7 |
| 滚动 + 无关通知 1000 | 166.6 / 225.9 → 164.7 / 192.7 | 90/90 → 90/90 | 16.29 → 15.14 | 87.0 → 83.7 |

上述是 Linux、非优化 TestPlatform 的实际 CPU 测量，不是原生 GPU、合成器、屏幕呈现或用户 FPS；没有用它宣称达成 16.7 ms。未运行原生 Windows/macOS、Linux 桌面会话。
- 实现与关联验证提交：`e9a6f5f2`。
