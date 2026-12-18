# Issue 24 · GPUI 视图取消、定点图标更新与缓存上限

Status: resolved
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

- [x] 单测验证 `TaskSlot` 覆盖赋值或弹窗实体释放时，独享的 Tokio 读任务被立即中止（`AbortOnDrop` 生效、计数递增）。
- [x] 单测验证 `CatalogStore::patch_icon_batch` 更新非搜索结果应用时不递增 `search_revision`，且图标正确写入所有对应索引位。
- [x] 单测验证 `IconStore::drain_preload_queue` 入队 60 个 URL 时同时在途数 ≤ 12；`trend_session` L1 过期失效且条目数 ≤ 200。
- [x] `cargo test --locked -p yezi-gpui` 全部通过。
- [x] 两个视图共享同一读取时关闭其中一个，存活视图仍收到结果。销毁后迟到结果不写回。

## 边界与交付

严禁把下载安装、卸载、设置持久化等不可随意中断的写任务塞进随视图销毁的 `TaskSlot`。

## Comments

### 实施与验收 · Dot Linux

- 只让详情、开发者、讨论、精选、最新、分类、趋势、广场和搜索视图持有各自可取消的**读取**槽。替换查询、离开路由或关闭对应弹窗时中止独享异步读取，并在前台保留路由、会话和请求代际防线。无法抢停已在阻塞池执行的读取，迟到结果仍不得发布。多搜索读者共用 AppStore，只在最后一位离开时中止该路由的读；全局图片生产者仍不随某一个观察者取消。写入、评论/投票、图标轮换、下载/安装/卸载及 22 的共享启动和回填不迁入视图读槽。
- 图标更新按七路位置索引定点写透，合并目录复用首匹配位置并补全同键重复槽。只有搜索列表的图标内容实际改变才推进 revision。图标预热前端并发上限 12；旧会话仍占未真正结算的容量，但不得写入新会话。趋势 L1 分榜 TTL 1h / 12h / 5min，容量 200，触达更新 LRU 位置，陈旧/错误响应不续期。
- 改前冻结 28162870（包含 22），实际 TestPlatform + Tokio 三个探针复现旧路径：实体已释放的 detached 读仍完成、60 个 URL 同时前端派发、与搜索无关的图标仍增 search revision。DB/Core/Net/GPUI 冻结源码均实编。改前 ELF SHA-256 1ac800b6e9383f2ea2d80d5c599026d9043430a802ef00fa55c37f87d8c7ad3b。首两次共享缓存错配未纳入测量。受探测生产文件、Core/DB/Net 及 Tauri 在已签 21 的候选基础上均字节相同。
- 同源 Tauri DOM/JS 对照 5 文件 74/74：迟到应用与文档图片不回填新界面、趋势 TTL 与 200 条限额、现有图片 JS 队列 mock 并发 ≤4。Tauri 榜缓存按写入顺序回收，本票按要求给 GPUI 真正 LRU。DOM 停收不代表 IPC 或 HTTP 真取消。无原生 Windows/macOS 或桌面 WebView 测试。
- 最终冻树 `3ec96b36b9bddcad6d47e8c40c4d39527ddfdd5a`（含已签 23）+ 独立 24 源码。DB/Core/GPUI 均真实重编；ELF SHA-256 `f2806cdd07d945c86c8796b5fb28a657a114bb3314cc577c306c28b45a8c3a52`。七项 GPUI 实测 7/7，另两项历史回归 2/2。候选单次观察到旧 Tokio future 析构及新结果为 **764 µs**，不是应用性能基准。真实 ModalHost 关闭后即使实体仍被别处持有也中止读取，放行后迟到回包写入 0 次；两个写入回执丢弃后，重新打开 SQLite 仍见 `daily → weekly` 按序落盘。两个可渲染读者共享一张本地回环 SVG，移除首位后只发一次请求，剩余读者收到原字节，退出读者未再通知。
- 60 项预热前端峰值 **60 → 12**，候选 60 项全部结算；旧会话未结算工作仍占容量。真实目录夹具冷建索引扫 2,006 行，预热后定点改图 0 次全表扫描、8 个位置命中；无搜索交集的图标变更 search revision **+1 → +0**。缓存验收覆盖 200 条淘汰边界、触达提升 LRU、分榜 TTL 恰好到期和陈旧结果不续期。
- 复查旧语义：冻结基线同两个历史测试体 2/2 通过。V5 实际全包 **478 通过、2 失败**，没有隐藏。旧精选/最新/分类探针在离页后等待 3 个读回到前台，改为观测 3 次实际中止、0 次回包，并保留原 3 次启动、0 次预热、无离屏计数/列表写回的断言。目录源热变更若搜索页隐藏，只标脏、无读取或写回；复入真实搜索视图时只读一次，活动页移除后重查一次，旧结果不能写回，也不重置在线会话。广场重入只恢复已取消的脉冲，不重拉已有 feed；恢复后再进页不重发，旧世代不写回。
- `cargo fmt --all -- --check`、`cargo check --locked --offline -p yezi-gpui --all-targets`、同范围严格 Clippy `-D warnings` 均通过。同一 ELF 的 `cargo test --locked --offline -p yezi-gpui` **481 通过、0 失败**（92.42 s）；3 个仓库既有手动帧测试 ignored，且仅依 Dot Linux 规则过滤 3 个 socket 测试。没有为本票增加忽略或平台豁免。
- 实现与关联验证提交：`30285a80`。
