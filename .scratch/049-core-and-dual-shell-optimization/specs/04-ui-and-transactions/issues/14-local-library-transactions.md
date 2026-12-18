# Issue 14 · 本地库单事务与目录修订号一致性

Status: resolved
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

- [x] 6 个本地库变更路径均在单次 `BEGIN IMMEDIATE` 事务内原子提交，并递增 SQLite `catalog_projection_revision` 与内存快照 `revision` 保持一致。
- [x] 新增故障注入测试：模拟事务中途失败回滚时，SQLite 与内存目录均保持变更前一致状态。
- [x] `project_from_cache` 仅读取已有数据，不再在读路径直接写库；平台回填在独立异步写路径中正常生效。
- [x] `cargo test --locked -p yezi-catalog --lib` 全绿。
- [x] 在现有数据库与目录锁实现下覆盖并发提交、回滚、重新加载失败及重试。

## 边界与交付

保持本地库状态机（草稿/本地收录/已提交/转正归档）对外语义不变。

## Comments

- 修改前（Linux 云端，HEAD `c36c0d8e`）：六个 Core façade 写入口均经 `CatalogService`；核对发现数据库的个别状态变更内部已有事务，但图标、富卡、收藏/关注与目录发布位于外面且部分吞错；本地写未增加 SQLite 目录修订。TTL 命中先完成 read scope，再在原读入口调用两次平台补写。并发回滚和副作用按真实 SQLite 触发器/独立连接验证，不把静态确认当耗时测量。
- 实施：SQLite BEGIN IMMEDIATE 串行同库独立连接；6 条本地变更在域入口同一事务内写行、需变动时同步图标槽、校准收藏/关注、清理已收录单仓富卡并推进 revision，先预载完整视图再提交。事务失败不发布，成功后仅短暂交换内存；较旧 revision 发布被拒绝，SQLite 重载失败返回错误且可重试。没有为本票改变同源清单元数据刷新原有的 ownership revision 行为。
- TTL 命中只读：投影返回 `Option<PlatformBackfill>`，带目录 revision 和产生平台的原始详情输入；外层交给 Tokio 阻塞线程，在写前核对 revision、版本、基础平台、派生资产、forge/仓库及缓存时间，同一事务补齐远端/本地空平台、推进 revision 并准备视图。实际写入失败回滚但不影响缓存详情回包；Lite 原确定性 Other 及不在读侧写库的契约不变。
- 初轮现有 Lite 测试直接调用分阶段写助手，其调用更新为与生产相同的显式事务，原平台断言保留。现有跨连接删除测试保护已知同源 ownership 修订行为，没有修改其断言。新增 TTL 回归的本地收录夹具已补必填主页后重跑。独立冻结 DB 全量已 133/133；Catalog 最终整套正在重跑。
- 最终独立冻结：`c36c0d8e + 14`、单独 Cargo target，Linux `cargo test --locked -p yezi-catalog --lib` 462/462、`-p yezi-db --lib` 133/133、`-p yezi-core --lib` 203 通过、0 失败、11 原有 ignored，全部退出 0。在真实 TTL 读取中先确认没有回填；注入本地库 UPDATE 失败后远端行及修订均回滚，移除故障后双方同版落库；另测同标签换输入、较新本地库修订导致旧提示失效。原 Lite Other/跨连接删除功能断言保持并通过。六条新回归含两个独立 SQLite 连接并发、晚发布拒绝、读坏数据重载失败并重试。未运行原生 Windows/macOS；不报告性能数字。
- 实施提交：`7da5e47e`。
