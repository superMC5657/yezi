# Issue 09 · 统一 `prepare_cached`、消除 `LOWER(id)` 全表扫描与补齐事务分片

Status: ready-for-agent
Blocked by: 08

[S03 · 旧库迁移、查询与推荐](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [08](08-schema-v13-migration-and-pragmas.md)。直接后续为 [10](10-n-plus-one-and-manifest-etag-fix.md)、[13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）。

## 目标与复现输入

1. 10+ 处高频静态单行查询（`catalog.rs:405`、`details.rs:123`、`repo_cards.rs:416`、`cache.rs:67,152,246,434,488`、`custom_apps.rs:267`、`icon_cycle.rs:297`、`launchpad.rs:134,196`、`update_results.rs:118`、`rules.rs:11`、`lifecycle.rs:18,29,33,63,153`）绕过 `prepare_cached`；
2. `repo_cards.rs:423-427,531-533`、`affinity.rs:382`、`details.rs:395`、`etag.rs:212-215` 使用 `LOWER()` 击穿主键索引，其中 `delete_repo_etags_for_ids` 在循环内全表扫描复杂度达 $O(N \times M)$；
3. `get_repo_cards_batch_and_touch`、`toggle_favorite`、`set_frozen_status`、4 个 `custom_apps` 状态变更与 `enforce_asset_quota_lru_scanned` 缺少事务包裹；`load_raw_affinity_signals` 10 次读查询未进 `in_read_scope`；`get_detail_etag_rows`、`prune_update_results_not_in`、`get_launchpad_discussion_states_batch` 未分片且后者未在 SQL 过滤 `discussion_number`。

## 生产入口

- `crates/yezi-db/src/{lib.rs,catalog.rs,details.rs,repo_cards.rs,etag.rs,cache.rs,custom_apps.rs,icon_cycle.rs,launchpad.rs,affinity.rs,history.rs,rules.rs,update_results.rs,lifecycle.rs}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在 `Database` 新增 `query_row_opt_cached` 通用 helper，替换上述 10+ 处静态单行 `prepare`/`query_row` 调用。
2. `details.rs` 写入与查询均在入口归一化 `app_id` 为小写；移除 `repo_cards.rs`、`affinity.rs`、`details.rs` 中击穿主键的 `LOWER(id)` / `LOWER(app_id)` 条件。
3. `etag.rs` 写入时同步填充 `repo_id` 列；将 `delete_repo_etags_for_ids` 改写为基于 `repo_id IN (...)` 的 `BATCH_CHUNK` 分片批量删除。
4. 为 `get_repo_cards_batch_and_touch`、`toggle_favorite`、`set_frozen_status` 的多步写补齐 `with_immediate_transaction`；`clear_feed_feedback` 复用 `exec_write` 返回的删除行数移除前置 `SELECT COUNT(1)`；`cache.rs:604` 修复 $O(N^2)$ `retain` 为 `HashSet` 过滤。
5. 为 `load_raw_affinity_signals` 包裹 `in_read_scope`；为 `get_detail_etag_rows`、`prune_update_results_not_in` 与 `get_launchpad_discussion_states_batch` 补齐 `BATCH_CHUNK` 分片（后者在 SQL 层按 `(discussion_repo, discussion_number)` 精确过滤）。

资产淘汰事务由 13 负责，本地库状态转换由 14 统一负责。DAO 支持复用外层事务，禁止嵌套 `BEGIN`。分片排除查询要使用完整保留集，避免逐片 `NOT IN` 误删其他分片。

## 实施验收清单

- [ ] 新增 `EXPLAIN QUERY PLAN` 单元测试，断言 `is_cataloged_card_id`、`cataloged_card_ids_batch`、`load_signal_briefs`、`delete_repo_etags_for_ids`、`prune_api_etag_cache` 均命中主键或二级索引（无 `SCAN` 全表扫描）。
- [ ] 构造 >1,000 条 ID 输入测试 `get_detail_etag_rows`、`prune_update_results_not_in`、`get_launchpad_discussion_states_batch`，验证分片成功不触发 SQLite 999 参数上限报错。
- [ ] 本单涉及的多步写方法与并发读快照测试通过。
- [ ] `cargo test --locked -p yezi-db --lib` 全绿。
- [ ] 超过一批的保留 ID、混合大小写与空集均能保持正确删除范围。

## 边界与交付

保持全部 DAO 公开方法签名与业务语义向后兼容。

## Comments
