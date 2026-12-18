# Issue 10 · 消除 `cached_manifest_etag` 全量解析与 `card_hydrator`/Launchpad N+1

Status: resolved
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

- [x] 新增回归测试验证 `cached_manifest_etag` 即使面对故意置为无效 JSON 的 `items_json` 仍能直接返回正确 ETag（证明零反序列化）。
- [x] 新增查询计数断言测试：20 条未收录应用调用 `recently_viewed_deferred`，SQL 执行次数保持常数级（≤ 6 次），不再随 $N$ 线性放大。
- [x] `cards_from_repo_payloads_offloaded`、`write_public_trend_cards`、`confirmed_icon` 与 Launchpad 互动在既有单测及新增回归下全绿且零冗余查询。
- [x] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-catalog --lib` 全绿。

## 边界与交付

严格保持卡片水合结果、Launchpad 基线计数与 ETag 语义与现行契约一致。

## Comments

- Dot Linux / Rust 1.100.1，执行 `recent_twenty_uncataloged_rows_query_count`，真实 SQLite trace（20 条未收录、每条含约 352 KiB README、原坐标大小写需回退 ETag）。改前从 `5c5af0f3` 独立导出且只叠 trace 夹具：63 条 SQL；改后相同入口与数据：5 条 SQL（减少 58 条、约 92%），均 exit 0。回归上限 6 条，详情 SELECT 不含 README、版本载荷和更新日志，不用两次无锁编译日志估算耗时。
- v14 在旧库事务中一次回填轻量平台投影和 Launchpad 基线；新写入同步维护。继续校验官方镜像补位与第三方快照信任状态；仅取 ETag 时不读取 `items_json`，完整投影仍走原校验。Star 组卡复用预读快照；公开趋势的 304 仅更新匹配该 ETag 和响应体的条目。

- 保留原条件请求的损坏保护：底层 ETag 可独立读出，实际 HTTP 只复用已校验的快照；覆盖正文、ETag 或信任级别的 SQL 写入自动清除复用资格。旧库可在启动原有全量校验中取得同样资格，无需为正常快照强制重新下载。保留原坏快照投影清理断言，新增 200 → 损坏后无条件 200 → 修复后 304 的本地 HTTP 回归。
- Launchpad 测试覆盖三源优先级、304 touch 改变首选源、坏正文仍以预建索引计数、更新与索引写失败整体回滚、容量裁剪级联。v14 注入命名冲突时 v13 数据、索引与戳完整保留，去除阻塞后跨两次开库重试并验证平台投影与历史基线。
- 门禁（均 exit 0）：共享树含 13 的 `cargo test --locked -p yezi-db --lib` 133/133；隔离 10 树 `cargo test --locked -p yezi-catalog --lib` 453/453、`cargo test --locked -p yezi-core --test tauri_upgrade_bridge` 5/5；这些套件无忽略或过滤。隔离树以 5c5af0f3 同一基线导出，只叠 10 变更，不包含并行 HTTP 客户端替换；共享集成仍独立验证。格式与 diff 检查通过。本票未运行 Windows/macOS 原生验收。
- 同一隔离树 `cargo test --locked -p yezi-core --lib multisource_tests` 9/9，exit 0（205 项是包内焦点筛选，不是平台豁免）。真实本地 HTTP 捕获确认，损坏前后两个请求无 `If-None-Match`，修复后的第三个请求恢复条件头，收到 304 并保留投影。
- 实施提交：`0fe2c7b9`。
