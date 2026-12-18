# Issue 36 · 配额即时广播、快照一致性与合并落库

Status: ready-for-agent
Blocked by: 02, 22, 34

[S11 · 任务关停、实例隔离与缓存维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[34](34-task-tracker-and-concurrency-gates.md)。直接后续为 [37](37-periodic-cache-maintenance.md)、[46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）、[48](../../14-conditional-rollout/issues/48-eventhub-optimization.md)（S14）。

## 目标与复现输入

配额事件即时展示，减少逐条 SQLite 写入，保证重同步和启动读取最新值。

## 生产入口

`crates/yezi-core/src/runtime.rs` 的 quota 接收、重同步与关闭逻辑，`services/facades.rs`、`yezi-db` 配额 DAO 与两壳订阅。

## 实施范围

1. 复用 02 的实例内权威状态，按账号/主机和代际先更新再广播。02、22 的快照和设置页读同一来源，禁止用落后的 DB 值覆盖新事件。
2. 合并脏项，约 1.5 秒定时单事务写入。成功只清除已写版本，新事件与失败项保留重试。持续事件不能无限推迟落库。
3. 接入 34 的退出顺序，停止生产后排空接收队列和最终写入，失败可观测。切换账号或 401 后隔离旧数据。

## 实施验收清单

- [ ] 使用可控时钟在一个周期内发送 50 次事件，均即时广播，连同关停最多两次批写。未刷新时触发 Lagged 与启动快照，均看到最新值。
- [ ] 覆盖持续事件、乱序、失败重试、写入途中再更新、登出与退出重启。运行 Core、DB 和两壳回归。

## 边界与交付

独立于数据库连接池选型，复用现有写事务。

## Comments
