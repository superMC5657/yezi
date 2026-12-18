# Issue 14 · 本地库单事务与目录修订号一致性

Status: ready-for-agent
Blocked by: 09, 13

[S04 · GPUI 主线程与本地库事务](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [09](../../03-sqlite-queries/issues/09-statement-cache-and-lower-index-fix.md)（S03）、[13](13-eliminate-fs-io-in-db-transactions.md)。直接后续为 [19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[42](../../13-installer-reliability/issues/42-installer-recovery.md)（S13）。

## 目标与复现输入

1. `catalog_service/sync.rs:328-426` 中 6 个本地库变更入口（`persist_custom_draft`、`collect_local_app`、`revert_collected_to_draft`、`withdraw_submitted`、`mark_submitted`、`delete_custom_app`）各自执行 4+ 次独立 autocommit DB 写入，且仅递增内存 `generation`、不递增 SQLite `catalog_projection_revision`，导致内存与 DB 版本分裂；
2. `catalog_service/mod.rs:357-363` 的 `sync_collected_from_db` 用 `let _ = self.sync_from_db(db)` 静默吞错；
3. `repositories/detail_service.rs:248-252` 的 `project_from_cache` 在读缓存期间同步写 `catalog_apps` + `custom_apps`（两次独立 autocommit）并修改内存目录。

## 生产入口

- `crates/yezi-catalog/src/github/catalog_service/{mod.rs:200-370,sync.rs:325-430,sources.rs:260-300}`
- `crates/yezi-catalog/src/repositories/detail_service.rs:120-260`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 串行化目录写操作，为 6 个本地库变更入口分别使用一次 `with_immediate_transaction`：在同一事务内完成 `custom_apps` 更新、`is_cataloged` 回填、图标槽收录标记、已收录富卡清理并递增 `catalog_projection_revision`，事务提交成功后发布携带同一 `revision` 的目录视图，现有锁仅保护短时内存替换。
2. 移除 `sync_collected_from_db` 中的 `let _ = self.sync_from_db(db)`，显式传播错误，确保 DB 与内存快照绝不静默漂移。
3. 剥离 `detail_service.rs::project_from_cache` 的读路径写副作用：将平台回填抽为显式返回值 `Option<PlatformBackfill>`，由外层异步流程通过单次写事务落盘并触发快照刷新，使 `project_from_cache` 成为纯只读操作。

由核心定义目录修订号。19 仅维护渲染索引和本地显示维度。提交后发布失败时标记失效并从 DB 重建，禁止旧代覆盖新代。

## 实施验收清单

- [ ] 6 个本地库变更路径均在单次 `BEGIN IMMEDIATE` 事务内原子提交，并递增 SQLite `catalog_projection_revision` 与内存快照 `revision` 保持一致。
- [ ] 新增故障注入测试：模拟事务中途失败回滚时，SQLite 与内存目录均保持变更前一致状态。
- [ ] `project_from_cache` 仅读取已有数据，不再在读路径直接写库；平台回填在独立异步写路径中正常生效。
- [ ] `cargo test --locked -p yezi-catalog --lib` 全绿。
- [ ] 在现有数据库与目录锁实现下覆盖并发提交、回滚、重新加载失败及重试。

## 边界与交付

保持本地库状态机（草稿/本地收录/已提交/转正归档）对外语义不变。

## Comments
