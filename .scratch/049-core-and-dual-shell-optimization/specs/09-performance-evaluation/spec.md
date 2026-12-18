# 049 / S09 · 数据库、目录与事件性能评估

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

分别决定数据库连接池、目录快照和事件优化是否值得进入生产。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。采用[统一测量方法](../../executor.md#measure)，按[三项启用条件](../../executor.md#gates)分别记录结论。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [29 · 数据库争用基准与跨连接库存一致性原型](issues/29-db-concurrency-evaluation.md) | [08](../03-sqlite-queries/issues/08-schema-v13-migration-and-pragmas.md)（S03）、[10](../03-sqlite-queries/issues/10-n-plus-one-and-manifest-etag-fix.md)（S03）、[12](../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[13](../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[14](../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04） | 049-11、049-12 |
| [30 · 分别评估目录快照与 EventHub 热路径](issues/30-event-and-catalog-evaluation.md) | [02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[11](../03-sqlite-queries/issues/11-recommend-text-and-featured-hotpath.md)（S03）、[14](../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）、[15](../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[19](../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06） | 049-04、049-15 |

## 生产入口

`yezi-db/src/{lib.rs,apps.rs}`、`yezi-catalog/src/github/catalog_service/`、`yezi-net/src/events.rs` 与双壳回归夹具。

## 实施顺序与边界

1. 29 对比后台隔离、串行写入和多连接原型。先证明库存、修订号和事务回滚一致，再评价读写性能。
2. 30 分开测量索引预计算和目录锁替换、非信号快速路径和事件载荷共享。记录各子项，不改变生产依赖。

## 验收与交接

- **验证方式**　按执行计划的测量方法固定负载、预算和噪声阈值。至少五轮配对测试，记录耗时、工作集、样本和失败场景。
- **完成条件与交接**　29 写 DbPool 结论，30 分别写 Catalog、EventHub 结论。三者独立交给 S14，记录 keep 后继续主线。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S10 · HTTP 连接池、重试与请求合并](../10-http-requests/spec.md)。
