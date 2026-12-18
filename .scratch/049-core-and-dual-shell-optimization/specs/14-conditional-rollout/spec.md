# 049 / S14 · 按实测启用的核心重构

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

逐项复核三项采用条件，只交付仍有独立收益的改造。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。本规格按[条件实施规则](../../executor.md#gates)逐项核对，不能只凭前置已完成就开工。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [46 · 数据库连接池与后台调用迁移](issues/46-dbpool-rollout.md) | [29](../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[36](../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11）、[37](../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）、[40](../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）、[41](../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12）、[43](../13-installer-reliability/issues/43-installer-async-blocking-offload.md)（S13）、[45](../13-installer-reliability/issues/45-structured-net-and-app-errors.md)（S13） | 049-11、049-12 |
| [47 · 目录读路径按测量结果优化](issues/47-catalog-snapshot.md) | [30](../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[41](../12-assets-and-caches/issues/41-core-typed-search-starred-enrich-caches.md)（S12） | 049-15 |
| [48 · 事件载荷与信号同步按测量结果优化](issues/48-eventhub-optimization.md) | [30](../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）、[36](../11-runtime-lifecycle/issues/36-quota-consistency.md)（S11） | 049-04 |

## 生产入口

`yezi-db` 的连接与库存读取、`yezi-catalog` 的目录视图、`yezi-net` 的事件通道及两壳消费者。

## 实施顺序与边界

1. 46 核对 29 的库存一致性和关停写入结果。47、48 分别查 30 的目录与事件结论，只启用通过对照的子项。
2. 三张票互不依赖。每项先核对全部直接前置及当前 HEAD 的复测结果。结论为 keep 时保留原实现与 needs-triage 状态。

## 验收与交接

- **验证方式**　按 S09 的同一方法复测，回归两壳慢库、目录发布、事件补发和关停。改动后运行全量检查。
- **完成条件与交接**　三项均有可追溯结论，所有仍为 adopt 的项目均通过实施验收。缺少结论或平台证据时明确列为未完成。

将结果、环境和未验证项写入对应工单的 `## Comments`。返回[总计划核对结束条件](../../executor.md#release)。
