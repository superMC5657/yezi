# ADR-0014：趋势榜 L2 与治理

- 状态：Accepted
- 日期：2026-10-08
- 关联：ADR-0011（doforce 例外）、ADR-0010（小写 canonical）
- 修订：§1 的载荷形态、§5 的字节上限与 §8 的写透口径由 ADR-0027 取代——`trend_board_cache` 只存 `{ v: 2, items }` 排行索引（64 KiB / 30 行），仅在抓榜成功时写一次，单仓富卡改存 `repo_card_cache`。

## 1. 表结构

- `trend_board_cache(cache_key TEXT PK, board TEXT NOT NULL, payload_json TEXT NOT NULL, payload_bytes INTEGER DEFAULT 0, cached_at INTEGER)` + `idx_trend_board_cache_board(board)`，定义于 `db/schema.rs::init_schema`。
- 后端命令 `get_trend_board`（`commands/trends_cache.rs` 转发至 `trends::service::get_trend_board`）：统一接管上游抓取、解析、排序与 SQLite `trend_board_cache` 读写，请求键经 `#[tauri::command(rename_all = "camelCase")]` 桥接（前端 `forceRefresh` → 后端 `force_refresh`），直接返回 `TrendBoardResponse`；前端不再直接读写 L2 表。

## 2. Key 归一（小写，读写同源）

- 前端 `buildTrendsCacheKey(board, opts)=board|lang|cat`（`src/services/trends/cache.ts`）与后端 `build_trends_cache_key` / `build_doforce_cache_key`（`crates/yezi-catalog/src/trends/service.rs`）统一按 `trim().to_ascii_lowercase()` 生成三段缓存键，各榜仓 ID 经 `canonical_app_id` 归一化为小写 `owner/repo`。

## 3. TTL / 抖动 / 清扫双档

- 新仓榜在 GraphQL 查询失败时可展示同一会话的公开仓库旧页。共享核心透传 `stale: true`，保留 SQLite 中原有的榜单和检查时间。Tauri 与 GPUI 均可展示旧页，且不延长内存缓存的有效期。
- 榜缓存一级内存分档（前端 `trendsCache`，`trendsBoardTtlMs`）：daily 1h，weekly/monthly/new/rising/healthy 12h，其余 5min（`CACHE_TTL_MS`）；后端 `DOFORCE_SHARED` 12h；前端 enrich 12h；榜缓存二级落盘双档（`TrendCacheTarget::ttl_secs`）：daily 1h，其余 12h。
- 榜缓存二级落盘有效 TTL = 基线 - min(key 稳定抖动 0-30s, 基线/4)，只扣减不延长；`elapsed<0`（时钟回拨/未来戳）一律按过期；当 L2 超过新鲜度 TTL 后若网络重拉失败，后端 `fetch_direct_board_with_l2` 与 `fetch_doforce_shared` 自动回退读取 SQLite 中未超 7 天保留窗口的陈旧快照（`stale: true`，前端仅写回非陈旧快照到 L1）。
- 响应带榜单取得时间 `cached_at`。回退旧快照时 `status` 仍为 `ok`，同时保留 `stale: true` 和本次失败的 `error_kind`，界面可在原列表旁说明原因。
- 六榜都接受语言筛选。日、周、月榜和新仓榜把语言交给上游，rising 与 healthy 在共用的 doforce 文档上按语言筛选，不增加请求。语言名限 40 个字符，只含字母、数字、空格和 `+#-.`。
- 保留窗口清扫（`prune_expired_trend_board_cache`）：统一保留 7 天（`604800s`）供弱网/离线回退，未来戳保留；启动时 best-effort 调一次，无 timer。前端切榜顺手 `sweepExpiredTrendsCache + sweepExpiredTrendEnrichCache`（`fetchTrendsResult` 入口），不加 `setInterval`。

## 4. 内存有界

- `trendsCache` 200 条写时 FIFO 删最旧；`Repo Enrich Cache`（`services/repoEnrichCache.ts`，600 条，经 `putCard` 单入口写入裁剪）；后端 `DOFORCE_SHARED`（32 条按最旧时间戳淘汰）+ `DOFORCE_INFLIGHT` 同键单飞。

## 5. 两级字节上限 + dataURI 禁入

- 后端 `encode_trend_l2_payload` 预检单榜排行索引 `TREND_DB_PAYLOAD_MAX_BYTES=32KB`，超限跳过写盘并记录 `persist skipped`；DB 层 `TREND_BOARD_CACHE_MAX_BYTES=512KiB` 硬拒绝（`trend_board_payload_too_large`，不落库）。
- 仅 `v: 2` 排行索引（`id/stars/stars_gained/forks/language`）写入 `trend_board_cache`，`data:` 字符串与富卡本体永不进入 L2；单仓富卡驻留 `repo_card_cache`（ADR-0027），图标驻留 `iconStore` M1 内存与后端 `icons/` 磁盘。

## 6. 批量 40

- BE `enrich_trend_repos`：`take(40)` 兜底截断，结果按入参保序；远端拉取见 ADR-0026 §2.2。
- FE `enrichTrendRepos`：单次批量 40 上限（`missing.slice(0, 40)` 一次取回，避免第二片顶掉第一片慢尾）；整批失败即整批缺席（不抛错，缺席留占位，榜单永不置空）。

## 7. 429 透传（单次重试）

- 后端 `trends/http.rs` 在 429 分支经 `resolve_retry_after_delay_ms` 解析 `Retry-After`（支持秒数与 RFC 2822 日期，上限 60s，缺省 5s；超限返回 `retry_after_ms: None` 不重试）。
- `trends/service.rs::fetch_doforce_with_retry` 在拿到有效 `retry_after_ms` 后睡眠并恰好重试一次；仍失败时保留诊断信息并由上层宽事件统一落盘 `retried_429=true`。

## 8. 关联能力与守卫

- recents 治愈：`get_recently_viewed_apps` 经 `card_hydrator::recently_viewed` 批量水合 + `App.tsx` recents heal，富卡非占位简介治愈占位行。
- 详情占位守卫：`detail_fetch.rs` `is_placeholder_description`/`repo_real_description_from_etag` + `App.tsx` 的 `snapshotTrendEnrichCache`/`handleOpenDetail`/`useDetailCacheSync`，占位不覆盖。
- 富卡全量同步 confirmedOther：`cache.ts` `TrendCacheEnvelope confirmedOther`（版本以字段 `v:1` 表达）+ `enrich.ts` loading-vs-concrete merge/settle/lite。
- 图标门控：`Header.tsx`/`catalog_detail.rs`/`AppIcon.tsx` uncataloged-only cycle + recents fallback + warmup。
- 交互 chrome：`TrendsView` refresh 按钮 + `useTrendBoard forceRefresh` + localStorage tab memory + locales + 卡片对齐 CSS。
