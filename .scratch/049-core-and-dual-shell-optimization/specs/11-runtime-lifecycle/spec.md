# 049 / S11 · 任务关停、实例隔离与缓存维护

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

长会话控制后台并发，事件恢复能读到尚未写库的最新配额。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [34 · `CoreRuntime` 任务托管、`shutdown()` 与全局并发闸门](issues/34-task-tracker-and-concurrency-gates.md) | [07](../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[12](../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[33](../10-http-requests/issues/33-generic-singleflight-adoption.md)（S10） | 049-20 |
| [35 · 按实例隔离可变状态与限流告警](issues/35-runtime-isolation.md) | [31](../10-http-requests/issues/31-http-client-registry-and-proxy-herd.md)（S10）、[34](issues/34-task-tracker-and-concurrency-gates.md) | 049-21 |
| [36 · 配额即时广播、快照一致性与合并落库](issues/36-quota-consistency.md) | [02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[22](../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[34](issues/34-task-tracker-and-concurrency-gates.md) | 049-12 |
| [37 · 周期性缓存维护与无界表裁剪治理](issues/37-periodic-cache-maintenance.md) | [07](../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[13](../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[34](issues/34-task-tracker-and-concurrency-gates.md)、[36](issues/36-quota-consistency.md) | 049-22 |

## 生产入口

`yezi-core/src/runtime.rs`、`yezi-net` 的信号与代理、`yezi-catalog` 的图标和同步任务以及 `yezi-db` 清理入口。

## 实施顺序与边界

1. 34 区分可取消读取和必须持久化的写入。35 用两个实例定位共享污染，沿用 31–33 的实例对象。
2. 36 先更新运行时状态再广播，批写不得清除更新中的脏项。37 复用 07 的清理入口，保留仍被引用的恢复记录。

## 验收与交接

- **验证方式**　使用可控时钟、两套数据目录和失败写入夹具，测试配额补发、重启读回、长会话裁剪和关停耗时。本规格结束后运行[全量检查](../../executor.md#test-commands)。
- **完成条件与交接**　交付退出顺序与实例隔离证据。40 复用清理机制，41 复用实例边界，46 必须复测关停写入。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S12 · 本地资产协议、色调与分页缓存](../12-assets-and-caches/spec.md)。
