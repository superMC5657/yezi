# Issue 24 · GPUI 视图取消、定点图标更新与缓存上限

Status: ready-for-agent
Blocked by: 19, 20, 22

[S07 · 启动聚合、视图取消与稳定版自更新](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[20](../../06-gpui-render/issues/20-gpui-image-decode-bounds-lru-and-tone.md)（S06）、[22](22-startup-and-platform-batch.md)。直接后续为 [27](../../08-shared-models/issues/27-shared-domain-models-in-yezi-model.md)（S08）、[33](../../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10）、[41](../../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）。

## 目标与复现输入

1. `app_runtime.rs:106-170` 的 `spawn_core` 封装了 `AbortOnDrop` 以便丢弃 `gpui::Task<()>` 时立即中止 Tokio 任务，但全库 **89 处调用点全部 `.detach()`**，导致关闭详情/开发者/讨论弹窗、快速切页或连续搜索时，旧 GitHub API HTTP 请求与 DB 查询仍跑到结束，白耗配额与线程。
2. `stores/catalog_store.rs:325-341` 的 `patch_icon_batch` 每批图标到达都线性扫描全部 7 个 `Vec` 并为每个应用分配新 `String`，还无条件递增 `search_revision` 触发搜索投影失效。
3. `stores/icon_store.rs:1411-1471` 的 `drain_preload_queue` 无前端并发上限，一次最多派生数百个 `cx.spawn` + `oneshot`。
4. `stores/app_store/platform.rs:97-176` 的平台回填未预查 `RepoEnrichCache` 也未将回填结果写回 `RepoEnrichCache` 与 `search.list_cache`（与 Tauri 行为分叉）。
5. `views/trends/trend_session.rs:111-137` 的趋势 L1 内存缓存为无界 `HashMap` 且无 TTL 过期策略（Tauri 具备分榜 1h/12h/5m TTL 与 200 条上限）。

## 生产入口

- `apps/gpui/src/app_runtime.rs:106-175`
- `apps/gpui/src/stores/{app_store/startup.rs,app_store/platform.rs:95-185,catalog_store.rs:320-345,icon_store.rs:1405-1475}`
- `apps/gpui/src/views/{featured,latest,categories,trends,launchpad,search}` 及 `apps/gpui/src/modals/{app_detail,developer_profile,launchpad_discussion}`
- `apps/gpui/src/views/trends/trend_session.rs:105-150`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **激活 `AbortOnDrop` 取消**：封装轻量 `TaskSlot`（`Option<Task<()>>` / key-mapped 槽位），接入 `AppDetailModal`、`DeveloperProfileModal`、`LaunchpadDiscussionModal`、`FeaturedView`、`LatestView`、`CategoriesView`、`TrendsView`、`LaunchpadView`、`SearchResultsView` 的异步拉取任务；覆盖旧请求或弹窗/视图销毁时立即 Drop 触发中止（写操作/安装任务仍按业务语义独立保留 `.detach()`）。
2. **局部更新与有界并发/缓存**：
   - `CatalogStore::patch_icon_batch` 利用 `merged_positions()` 及 `full_catalog_apps` 索引做 O(K) 定点更新，仅当 `search_local_apps` / `online_apps` 实际命中时才递增 `search_revision`；
   - `IconStore::drain_preload_queue` 限制同时在途前端任务 ≤ 12，完成后按需补位；
   - `trend_session.rs` L1 缓存补齐与 Tauri 一致的分榜 TTL（日榜 1h / 周月新榜 12h / 其余 5m）与 200 条 LRU 上限。

22 已负责平台回填与启动。视图仅撤销自己的订阅，底层若有其他等待者必须继续交付。33 负责通用共享请求实现。

## 实施验收清单

- [ ] 单测验证 `TaskSlot` 覆盖赋值或弹窗实体释放时，独享的 Tokio 读任务被立即中止（`AbortOnDrop` 生效、计数递增）。
- [ ] 单测验证 `CatalogStore::patch_icon_batch` 更新非搜索结果应用时不递增 `search_revision`，且图标正确写入所有对应索引位。
- [ ] 单测验证 `IconStore::drain_preload_queue` 入队 60 个 URL 时同时在途数 ≤ 12；`trend_session` L1 过期失效且条目数 ≤ 200。
- [ ] `cargo test --locked -p yezi-gpui` 全部通过。
- [ ] 两个视图共享同一读取时关闭其中一个，存活视图仍收到结果。销毁后迟到结果不写回。

## 边界与交付

严禁把下载安装、卸载、设置持久化等不可随意中断的写任务塞进随视图销毁的 `TaskSlot`。

## Comments
