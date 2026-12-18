# Issue 29 · 数据库争用基准与跨连接库存一致性原型

Status: ready-for-agent
Blocked by: 08, 10, 12, 13, 14

[S09 · 数据库、目录与事件性能评估](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

评估工单。直接前置为 [08](../../03-sqlite-queries/issues/08-schema-v13-migration-and-pragmas.md)（S03）、[10](../../03-sqlite-queries/issues/10-n-plus-one-and-manifest-etag-fix.md)（S03）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）。直接后续为 [46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）。

## 目标与复现输入

判断消除 UI 同步访问后，SQLite 争用是否仍影响用户操作。

## 生产入口

`crates/yezi-db/src/{lib.rs,apps.rs}`、`crates/yezi-core/src/{runtime.rs,services/installer_query.rs}`、安装、扫描与目录测试夹具。

## 实施范围

1. 文件库 WAL 上重放启动、目录同步并发搜索、盘点、安装写入与长事务。比较现有锁加后台隔离、单写串行方案、1 写加多个只读连接的最小测试原型。记录锁等待、读写 p50/p95、吞吐、工作集与退出排空时间。内存库单独跑一致性，不能代替文件库结论。
2. `Inventory` 的 `missing`、`revision` 当前仅属于连接。原型优先把所有依赖库存的读写和盘点串行交给同一权威连接。若共享快照，必须证明读到的记录和库存属于同一已提交版本。保留 uncertain、失败回滚与并发更新语义。
3. 固定数据、硬件、构建和负载，先记录可接受的开销与最小收益。预热后至少五轮配对测量。若当前实现或串行后台执行已满足预算，选择 keep。只有读等待确为瓶颈、收益稳定超出噪声与预设阈值、写入及内存预算达标且一致性通过，才建议 46。

## 实施验收清单

- [ ] 跨读取线程交替验证隐藏、单项点查、恢复、重装、未知状态、过期扫描及事务失败。真实文件库与内存降级均通过，或记录失败并拒绝迁移。
- [ ] 覆盖队列满、读取消、写入排空、panic 与关闭。记录命令、数据、限制和最小复现。缺少可靠结果时明确保留当前实现。
- [ ] 在 Comments 写 `DbPool: adopt` 或 `DbPool: keep` 及证据。

## 边界与交付

交付基准、测试原型和取舍。不得修改生产依赖与双壳接口。

## Comments
