# Issue 41 · 三大 L1+L2 缓存（Search / Starred / RepoEnrich）类型化收口至 `yezi-core`

Status: ready-for-agent
Blocked by: 22, 24, 33, 35, 39

[S12 · 本地资产协议、色调与分页缓存](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[24](../../07-shared-capabilities/issues/24-gpui-cancellation-and-cache.md)（S07）、[33](../../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10）、[35](../../11-runtime-lifecycle/issues/35-runtime-isolation.md)（S11）、[39](39-tauri-web-asset-url-and-icon-ready-direct.md)。直接后续为 [45](../../13-installer-reliability/issues/45-structured-net-and-app-errors.md)（S13）、[46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）、[47](../../14-conditional-rollout/issues/47-catalog-snapshot.md)（S14）。

## 目标与复现输入

后端 `trends_cache.rs:23-50` 与 `facades.rs:751-770` 仅以不透明 `payload_json: String` 存取搜索/Star 列表缓存，迫使 Tauri 与 GPUI 各自维护约 **2,900+ 行**几乎完全镜像的客户端 L1+L2 缓存状态机：
- 搜索列表缓存：`searchListCache.ts`（431 行）vs `search_store.rs`（516 行）；
- Star 列表缓存：`starredCache.ts`（161 行 + `starredMemory.ts`）vs `starred_store.rs`（423 行）；
- 单仓富卡池镜像：`repoEnrichCache.ts`（939 行）vs `repo_enrich_cache.rs`（439 行），另加三端重复的占位文案/协议/分类判定。

且前端读取 L2 缓存每次都要发起 2 次串行 IPC（`get_*_cache` → `get_repo_cards_batch`），登出/401 时各自独立清理私有 `@me:` 键极易漂移。

## 生产入口

- `crates/yezi-core/src/services/{trends_cache.rs,facades.rs,oauth.rs}`、`crates/yezi-catalog/src/repositories/card_hydrator.rs`
- `apps/tauri/src-tauri/src/commands.rs`
- `apps/tauri/src/services/{search/searchListCache.ts,starred/starredCache.ts,starred/starredMemory.ts,repoEnrichCache.ts}`、`apps/tauri/src/demo/tauri-mock.ts`
- `apps/gpui/src/stores/{search_store.rs,starred_store.rs,repo_enrich_cache.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **Core 层类型化缓存与单次水合**：
   - 在 `yezi-core` 统一封装实例内有界 LRU（L1）+ SQLite（L2）的 `SearchListCache`、`StarredFeedCache` 与 `RepoEnrichCache` 视图：
     - 统一查询归一化、key 构建、`v: 2` 体积上限保护、TTL 判定、占位元数据愈合（`is_placeholder_*` 单源化）；
     - 提供一次调用即返回**已水合 `AppSummary` 分页**的门面接口（`get_hydrated_search_page` / `save_search_page`、`get_hydrated_starred_page` / `save_starred_page`、`upsert_repo_card_from_detail`），消除两步串行 IPC；
     - 在 `oauth::revoke_oauth_session` 与 `OAuthExpired` 处单点联动清空内存 L1 + SQLite L2 的 `@me:` 私有条目。
2. **双壳瘦身为薄视图代理**：
   - Tauri `commands.rs` 暴露新类型化接口（并同步 `demo/tauri-mock.ts`），大幅瘦身 `searchListCache.ts`、`starredCache.ts`、`repoEnrichCache.ts` 为薄调用与视图订阅转发；
   - GPUI 大幅瘦身 `search_store.rs`、`starred_store.rs`、`repo_enrich_cache.rs`，消除重复 FIFO/TTL/解析/占位愈合与登出清理逻辑。
3. 复用 22 的批量回填和 33 的并发合并。L1 归属单一 CoreRuntime，私有键包含账号与会话代际。登出前已发出的请求不得在完成后重新写入私有数据。

## 实施验收清单

- [ ] `yezi-core` 单测验证搜索与 Star 缓存命中 L1/L2 单次返回已水合 `AppSummary`，`upsert_repo_card_from_detail` 正确合并非占位字段并跳过已收录目录项。
- [ ] `yezi-core` 单测验证调用 `oauth::revoke_oauth_session` 或触发 401 后，L1 内存与 SQLite L2 中的私有 `@me:` 搜索/Star/富卡条目同步清零，公共缓存不受影响。
- [ ] Tauri 与 GPUI 双端各自删减冗余镜像缓存逻辑（在 `## Comments` 记录净删减 LOC），搜索/趋势/Star/详情切换与登出回归全绿。
- [ ] 两实例、两账号、过期响应、平台回填后读取、单条失败与 Demo 通过。核对一次水合 IPC 和持久层 URL。

## 边界与交付

严格维护 ADR-0027 物理隔离边界：`repo_card_cache` 永不写入 `catalog_apps` / `custom_apps`，持久化层仅存远端 URL。

## Comments

- 未签收，未实施本票的统一缓存策略。35 的实例隔离已完成，但不能代替 39 的实际三类 WebView 验收。待 39 通过后再执行。
