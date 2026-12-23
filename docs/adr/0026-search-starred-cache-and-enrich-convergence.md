# ADR-0026：在线搜索、GitHub Star 与趋势富卡的缓存收敛

- 状态：Accepted
- 日期：2026-11-14
- 关联：ADR-0003（SQLite 持久化与 ETag 缓存）、ADR-0007（可配 TTL 缓存）、ADR-0010（规范应用标识）、ADR-0014（趋势榜 L2）、ADR-0015（统一图标获取与搜索对齐；本 ADR 修订其 §4、§5）、ADR-0019（资产面手动缓存；本 ADR 补充其 §2）、ADR-0025（动态系统代理）
- 落地计划：`.scratch/025-richcard-cache-and-pipeline-convergence/`
- 修订：§2.3 的富卡池准入（三态均入池并落盘 `repo_card_cache`）、§2.4 的分页桶形态（只存有序 id + L2 `search_list_cache`）与 §2.5 的 Star 快照信封（`v: 2` 按页 id 索引）由 ADR-0027 取代。
- 实现：`crates/yezi-catalog/src/github/search.rs`、`crates/yezi-catalog/src/github/developer_starred.rs`、`crates/yezi-catalog/src/github/http.rs`、`crates/yezi-catalog/src/repositories/card_hydrator.rs`、`crates/yezi-core/src/services/catalog_search.rs`、`crates/yezi-core/src/services/forge.rs`、`crates/yezi-core/src/services/network.rs`、`crates/yezi-db/src/cache.rs`、`crates/yezi-db/src/etag.rs`、`crates/yezi-catalog/src/oauth/mod.rs`、`src/services/repoEnrichCache.ts`、`src/services/trends/enrich.ts`、`src/services/search/searchListCache.ts`、`src/services/search/onlineRows.ts`、`src/services/starred/starredCache.ts`、`src/app/hooks/usePlatformBackfill.ts`、`src/app/hooks/useSearchState.ts`、`src/views/FavoritesView/useStarredFeed.ts`

## 1. 背景

在线搜索、趋势榜与收藏页「Star 同步」都把 GitHub 仓库渐进增强为 `<AppCard>` 富卡（`AppSummary` + 确认图标 + 平台）。只有趋势榜有完整的内存 + 落盘 + ETag 链路：搜索与 Star 列表每次都裸请求 GitHub，搜索平台回填恒强刷 `releases/latest`，同一未收录仓库在三个视图间互不复用平台推导，Star 列表重启后为空。匿名配额（60 次/小时）连续搜几个词即耗尽。

## 2. 决策

### 2.1 搜索与 Star 列表分页

- 登录后关键词搜索与本人、指定用户的 Star 列表分别用 GraphQL 的 `search`、`viewer.starredRepositories`、`user.starredRepositories` 按页批量取仓库元数据。请求与平台回填共用 5 个并发许可。
- 实例内按凭据会话、API 地址、查询和页大小隔离游标。最多保留 128 个列表，每个列表保留最近 8 个位置。跳页从目标位置或最近的前序游标出发，缺口每次最多跨 100 条，只取分页信息。目标页成功后才保存途中得到的游标。重取首页、拒绝访问、登出会清空相应游标，晚到的旧请求不能覆盖新请求的游标和回退页。

- GraphQL 的 `hasNextPage` 作为 `has_more` 传给两个客户端。隐藏仓库或忽略单个异常节点后，即使可见行不足一页，也按此字段续页。匿名搜索按过滤前的返回条数判断，单仓直查没有下一页。
- 登录态暂时失败时，优先使用当前会话最近成功的同查询、同页大小、同页码的 GraphQL 结果。实例内最多保留 64 页，更新某页时丢弃后续旧页，登出清空。没有匹配页时才使用可用的 REST 旧载荷。Star 重同步失败时保留当前列表，旧载荷不写为新鲜分页。

- 匿名关键词搜索（`/search/repositories`）、GitHub 单仓直查（`/repos/{o}/{r}`）与匿名 Star 列表（`/users/{u}/starred`）走 `github::http` 的 ETag 通道，键为规范端点 URL，存 `api_etag_cache`（上限 `API_ETAG_CACHE_MAX_ROWS = 3000`，按 `last_checked_at` LRU）。命令侧短锁预读 ETag 与旧载荷、`await` 期间零 DB、返回后单锁落库（`200` 写入、`304` touch），D7 有限重试与代理重探随通道继承。
- 只有旧载荷可解析时才发 `If-None-Match`；`304` 直接复用旧载荷。传输错误、限流（403/429）或 5xx 且有旧载荷时回退旧载荷：搜索标 `is_stale`，Star 列表返回 `StarredPageResult.is_stale = true`；404 不回退，401 经 `check_auth_expired` 通知。
- Star 列表 `304` 可能省略 `Link` 头：满页（原始条数 ≥ `per_page`）即视为还有下一页。
- `list_github_starred` 的 `forceRefresh` 只是手动同步透传位：匿名请求强刷同样携带 ETag，登录后重取第一页及续页游标。在线搜索的 `forceRefresh=true` 跳过 ETag 预读与本地富卡快径。
- 趋势 `new` 榜登录后按 `is:public` 通过 GraphQL 搜索并复核可见性，匿名走 REST 搜索；`github.com` HTML 与 doforce 永不携带凭据。

### 2.2 后端组卡收敛

- 搜索命中精选收录库（含本地收录）的行投影精选元数据（中文简介、官方图标、分类、预置平台），保留更大的远端 Star/Fork，用户轮换过的确认图标优先；未收录行走 `repositories/card_hydrator.rs` 统一水合与写透。
- 单仓直查与趋势 enrich 共用 `card_hydrator::write_through` 与 `card_hydrator::RemoteSnapshot::local_hit`（非强刷先查收录库 / 详情缓存 / 单仓富卡 / 仓库 ETag 载荷，再批量落盘与同步确认图标）。
- `card_hydrator` 在 `app_details` 未提供平台或真实版本时，零网络读取 `api_etag_cache` 中 `get_platforms_lite` 落下的 `releases/latest` 载荷（原大小写与小写端点各查一次），推导平台并取 `tag_name`。重启后三链路都能复原已知平台与版本。
- 趋势 `enrich_trend_repos` 的批量直查 `probe_icons = false`，首包只取仓库元数据；图标只由后台 `fetch_icons_stream(Trend)` 探一次，且只为未收录、无确认图标的仓入队。
- 趋势批量直查（`crates/yezi-catalog/src/github/repo_batch.rs`）：有令牌时，12 小时内没有查过的仓库（强刷时为全部）走 GraphQL，每 10 仓一组同时查询，每仓一个别名，不区分是否有 ETag。GitHub 的处理时间随仓库数增长，分组比整榜一次更快，单组失败也只影响本组。GitHub GraphQL 不接受匿名请求，未登录时逐仓走 REST，携带已有 ETag，并发上限 5。
  - GraphQL 节点转成 `/repos/{o}/{r}` 同形载荷，以空 ETag 播种 `api_etag_cache`，不覆盖已有 ETag 的行。
  - 同一请求带回最新正式版的标签与安装包清单，随卡片写入平台与版本；没有发布或没有可安装资产时记为已确认 Other。单仓平台查询命中这份结果，不再请求 `releases/latest`。安装包超过 100 个时不下结论，仍由单仓平台查询确认。
  - 单仓 `NOT_FOUND` 只让该仓缺席，即使本地有旧卡也不回填。其他别名错误或整组失败（401、限流、超时、5xx、无法解析）时，没有结论的仓库回退本地旧数据（富卡与 ETag 载荷取较新的一份），没有旧数据的保持占位，下次进入榜单再查；不逐仓改走 REST。匿名 REST 遇到限流时保留已发出的请求结果，尚未出队的仓库直接回退本地数据。
- 搜索和 Star 的首页、续页只取仓库元数据。组卡优先使用本地事实，平台缺口交给批量回填。
- 列表平台回填（`get_platforms_lite_batch`，搜索、Star 与趋势共用）：有令牌且未收录 GitHub 仓库缺少 12 小时内的平台结论时，每组最多 10 仓，最后一轮按所需请求数均分仓库，保留顺序和补查预算。GraphQL 查询只取最新正式版的标签与安装包清单，写入单仓富卡。匿名或资产分页不完整时逐仓校验 `releases/latest`，并发上限 5。整组故障和缺失节点共用每批两仓的补查上限，全局鉴权失败或限流时停止整个批次的 GitHub 补查，包括不参与 GraphQL 的收录仓库。查询期间登录会话变化则丢弃结果且不落库。
- GraphQL 请求层：
  - 趋势榜、平台回填、本地库、讨论、组织关注与 Star 列表共用 `github/graphql.rs`。401 仅对发出请求的有效登录会话上报。GraphQL 与 REST 配额相互独立，GraphQL 响应的配额头不写入 `github.com` 的 REST 配额槽位。

### 2.3 三链路共享单仓富卡池（Repo Enrich Cache）

- `services/repoEnrichCache.ts` 是跨视图读写口，自身持有 M1 卡片表与已确认 Other 表（12h TTL、600 条 FIFO），`services/trends/enrich.ts` 仅重导出供趋势域沿用。池里只放具平台摘要与已确认 Other；未确认的空平台永不入池；`data:` 图标与收录态标注（`source` / `status` / `is_cataloged`）在池入口剥离。
- 读：`assembleOnlineRowsWithIcons` 组装搜索与 Star 行时，缺平台的行从池里回填平台（占位版本同时换成真实版本）；`executeLiteBackfillBatch` 对池中已确认 Other 的未收录行（非强刷）直接落定，不发 `get_platforms_lite`。
- 写：平台回填拿到具平台或确认空平台后写回池（只写未收录行）；搜索结果中已带平台的行（收录投影、`releases/latest` 回填）同样写回。趋势榜沿用原写口，三视图互相预热。
- 列表顺序与分页缓存仍按视图隔离，只共享单仓派生字段。

### 2.4 分页列表缓存分桶与分级新鲜度

- `searchListCache` 按命名空间分桶（`search` / `starred`），每桶独立 50 条 FIFO；写入后 5min 内为新鲜（`SEARCH_LIST_FRESH_MS`），5–30min 可用但需重验，30min（`SEARCH_LIST_TTL_MS`）起驱逐，时钟回拨即驱逐。`clearSearchListCacheNamespace(ns, prefix?)` 供登出清 `@me:`。
- 在线搜索提交（非强刷）命中第 1 页：新鲜即零网络直出；5–30min 先展示再后台 `searchAppsOnline(force=false)` 静默重验，不重复弹成功提示。联网失败回退旧载荷时后端回包带 `is_stale: true`，前端照常展示但不写入 `searchListCache`，下次提交仍联网。首搜按钮传 `forceRefresh=false`，已搜过后的「重试在线搜索」传 `true`。常规搜索、翻页与平台懒回填一律 `forceRefresh=false`，复用 `app_details` TTL 与 `releases/latest` ETag。

### 2.5 Star 同步快照（Starred Feed Cache）

- SQLite `starred_feed_cache(cache_key, owner_scope, payload_json, payload_bytes, cached_at)` 纯透存信封 `{ v: 1, rows, pages, hasMore, emptyPages?, confirmedOther? }`：前端截至 3 页 / 60 条、剥离 `data:` 与收录标注、256KB 预检逐级降级；后端单条 512KiB 硬拒绝，启动清扫 7 天以上的行并只保留最近 15 个目标。
- 新鲜度由前端判定：12h 内新鲜，更旧的仅作离线兜底与 SWR 首绘。`localStorage['yezi.starred.opts']` 只记查询模式与公开用户名。
- `StarredFeed`：进入视图先从分页缓存恢复最近一次查询，没有则读取快照并按仓库 id 批量水合，不自动联网；切换目标先查分页缓存（新鲜直出，否则先展示再同步第 1 页），再查快照（12h 内直出，更旧先展示再同步）；对当前目标点同步时旧卡片留在屏上，第 1 页带强刷位经条件请求更新。快照仅在首屏同步或后续分页取得新鲜列表时写入，具体规则见 ADR-0027。
- 本人 Star 快照的键和归属均使用 `@me:<login>`，读写要求当前 OAuth 用户匹配且会话有效。手动登出始终清理本人快照，401 失效且无主机令牌兜底时同样清理。两种情况均清除 `/user/` ETag。前端在账号会话变化时清除私有分页缓存与查询记录。

### 刷新、在途请求与诊断

- `github/refresh.rs` 将双端的刷新参数映射到三种策略。`Cached` 允许命中有效缓存，缺失时按业务规则联网。轻量更新检查在此模式下只读本地。`Revalidate` 用于安装前详情校验、Star 同步、平台重查与显式检查更新，允许条件 GET。`Force` 用于手动重取详情、单仓、匿名搜索、趋势补全、清单和匿名讨论，跳过验证器。清单升级时重取完整正文，损坏的更新检查缓存可触发一次无条件自愈。
- 共享核心只合并同时在途、GitHub 仓库归一化顺序相同、来源和目录版本相同、凭据与刷新模式相同的平台请求。结果保留各调用方自己的别名和无效输入。顺序会影响补查预算，混合托管源各自独立处理。请求结束后释放结果，取消发起者时等待方可接手。
- 设置页按主机与 `resource` 分别展示 GitHub REST Core、REST Search 和 GraphQL。限额、剩余量与重置时间独立更新。只有主机默认配额写入 `host_tokens`，其余两类随会话清除。旧会话响应不能更新当前账号的配额。
- 开启调试日志后可查看 `github_metrics`。按实例和固定场景累计核心本地命中、HTTP 200、304、其他结果、旧数据回退和平台补查。P95 使用最近 128 个逻辑 HTTP 请求的耗时，包含内部重试。GraphQL 的 200 可同时包含业务错误。统计不含查询正文、仓库名、URL 或凭据，也不计界面直接返回的缓存。

## 3. 后果

- 重复搜索、重复同步与跨视图浏览同一仓库时，优先复用本地缓存。匿名请求即使返回 304 也要预留配额。
- 搜索与 Star 列表在网络失败时可显示旧结果，调用方需区分 `is_stale`。
- 三视图共享一个 600 条的富卡池，大量浏览时较早的派生条目会被挤出，到期后重新推导。
