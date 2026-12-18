# Issue 10 · 消除 `cached_manifest_etag` 全量解析与 `card_hydrator`/Launchpad N+1

Status: ready-for-agent
Blocked by: 09

[S03 · 旧库迁移、查询与推荐](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [09](09-statement-cache-and-lower-index-fix.md)。直接后续为 [29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）。

## 目标与复现输入

1. `catalog_service/sources.rs:144-159` 的 `cached_manifest_etag` 为读取单个 `etag` 字符串，读出整份 400KB+ `items_json` 全量反序列化并执行 `prepare_manifest` 校验后丢弃 `items`；
2. `card_hydrator.rs:142-222` 的 `recently_viewed_deferred` 在 DB 锁内最多触发 $7N+1$ 次单行查询且每次读取包含完整 `readme_markdown`/`releases_json` 的 `app_details`；
3. `card_hydrator.rs:1529-1540`（`cards_from_repo_payloads_offloaded`）先 `preload` 查 4 张表，再进 `write_through` 又查同样的 4 张表；`write_public_trend_cards:1274-1288` 在循环内逐条 autocommit `save_etag`/`touch_etag`；`confirmed_icon:1417-1421` 为查单个图标拉 4 张表；
4. `launchpad.rs:249-282,477-547` 每次点赞/评论/Star 都读出并完整反序列化最多 3×512KB Manifest JSON。

## 生产入口

- `crates/yezi-db/src/{catalog.rs,details.rs,launchpad.rs}`
- `crates/yezi-catalog/src/github/catalog_service/sources.rs:115-165`
- `crates/yezi-catalog/src/repositories/card_hydrator.rs:140-230,1240-1300,1415-1430,1520-1550`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `yezi-db` 新增 `get_catalog_source_etag(source_url)` 单列 SQL 查询，`sources.rs::cached_manifest_etag` 直接调用，零 `items_json` 读取与反序列化。
2. 在 `yezi-db/src/details.rs` 新增轻量投影批量查询 `get_app_detail_summaries_batch(ids)`（不查 `readme_markdown`、`changelog`、`releases_json` 大列）；重写 `card_hydrator::recently_viewed_deferred` 为一次收集候选 ID → 固定常数次批量查询 → 内存组装。
3. 重构 `card_hydrator`：
   - `cards_from_repo_payloads_offloaded` 将 `preload` 得到的 `RemoteSnapshot` 传给 `write_through` 复用，消除重复查 4 表；
   - `write_public_trend_cards` 将循环内的 `save_etag`/`touch_etag` 合并至单次 `with_immediate_transaction`；
   - `confirmed_icon` 改为直查 `app_icon_cycles` 单表。
4. 在 `launchpad.rs` 写入 `launchpad_feed_cache` 时同步维护轻量索引/基线表（或在 DB 表增量存储 `(feed_key, repo_id, discussion_repo, discussion_number, base_stars, base_upvotes)`），使 `manifest_baseline_for_discussion` 与 `update_launchpad_repo_stars` 零全量 Manifest 反序列化。

## 实施验收清单

- [ ] 新增回归测试验证 `cached_manifest_etag` 即使面对故意置为无效 JSON 的 `items_json` 仍能直接返回正确 ETag（证明零反序列化）。
- [ ] 新增查询计数断言测试：20 条未收录应用调用 `recently_viewed_deferred`，SQL 执行次数保持常数级（≤ 6 次），不再随 $N$ 线性放大。
- [ ] `cards_from_repo_payloads_offloaded`、`write_public_trend_cards`、`confirmed_icon` 与 Launchpad 互动在既有单测及新增回归下全绿且零冗余查询。
- [ ] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-catalog --lib` 全绿。

## 边界与交付

严格保持卡片水合结果、Launchpad 基线计数与 ETag 语义与现行契约一致。

## Comments
