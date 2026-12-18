# 049 / S04 · GPUI 主线程与本地库事务

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

快速改设置后能保存最后一次选择，文件操作不延长数据库事务。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [12 · GPUI 主线程卸载、设置写入顺序与首帧配置复用](issues/12-gpui-async-db-offload.md) | [01](../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[02](../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[03](../01-core-entry/issues/03-dual-shell-architecture-guards.md)（S01） | 049-14、050-05 |
| [13 · 根除 DB 事务与连接持有期间的同步文件系统 I/O](issues/13-eliminate-fs-io-in-db-transactions.md) | [09](../03-sqlite-queries/issues/09-statement-cache-and-lower-index-fix.md)（S03） | 049-13 |
| [14 · 本地库单事务与目录修订号一致性](issues/14-local-library-transactions.md) | [09](../03-sqlite-queries/issues/09-statement-cache-and-lower-index-fix.md)（S03）、[13](issues/13-eliminate-fs-io-in-db-transactions.md) | 049-16 |

## 生产入口

`apps/gpui/src/stores/app_store/`、`main.rs`、`yezi-catalog` 的 `detail_service.rs`、`icons/service.rs`、`catalog_service/sync.rs` 和 `yezi-db/src/cache.rs`。

## 实施顺序与边界

1. 12 将前台读写移到后台，按键串行保存，首帧只读一次必要配置。UI 序号不能替代写入顺序。
2. 13 按锁外扫描、事务决策、锁外清理拆开文件操作。14 每次本地库变更只提交一次，成功后发布同版目录。

## 验收与交接

- **验证方式**　用慢读、连续写失败、文件替换和事务故障注入运行 GPUI、DB 与 Catalog 测试。
- **完成条件与交接**　重启读回值与成功写入一致，失败不会发布新索引。19 消费目录修订号，22 复用配置与平台回填。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S05 · Tauri 订阅、图标与首屏](../05-tauri-render/spec.md)。
