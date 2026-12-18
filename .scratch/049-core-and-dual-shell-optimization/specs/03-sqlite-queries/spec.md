# 049 / S03 · 旧库迁移、查询与推荐

[049 执行入口](../../executor.md) · [共同约束](../../executor.md#contract) · [验证命令](../../executor.md#test-commands) · [验收记录](../../verification.md)

旧库升级可重试，批量查询减少重复读，推荐排序和理由保持一致。

## 本规格负责的工单

[本地工单目录](issues/) · 沿用 049 全局编号。按表中顺序推进，跨规格前置按链接核实。末列仅标明原审计来源。

| 工单与逐项验收 | 直接前置工单 | 审计来源 |
|---|---|---|
| [08 · 修复 v11 迁移提前返回并落地 Schema v13 索引与 PRAGMA](issues/08-schema-v13-migration-and-pragmas.md) | 无 | 049-07 |
| [09 · 统一 `prepare_cached`、消除 `LOWER(id)` 全表扫描与补齐事务分片](issues/09-statement-cache-and-lower-index-fix.md) | [08](issues/08-schema-v13-migration-and-pragmas.md) | 049-08 |
| [10 · 消除 `cached_manifest_etag` 全量解析与 `card_hydrator`/Launchpad N+1](issues/10-n-plus-one-and-manifest-etag-fix.md) | [09](issues/09-statement-cache-and-lower-index-fix.md) | 049-09 |
| [11 · 推荐分词、IDF 相似度与精选货架热路径零冗余分配](issues/11-recommend-text-and-featured-hotpath.md) | 无 | 049-10 |

## 生产入口

`yezi-db/src/{schema.rs,details.rs,etag.rs}`、`yezi-catalog` 的 `card_hydrator` 与 Launchpad，以及 `yezi-recommend/src/`。

## 实施顺序与边界

1. 08 先跑旧库升级与中途失败重试。09 再按规范化 ID 调整索引查询和分片，排除查询必须覆盖完整保留集。
2. 10 用批量投影与单列 ETag 减少反序列化。11 独立验证分词、相似度与推荐结果，不预设目录锁实现。

## 验收与交接

- **验证方式**　运行 DB、Catalog 和 Recommend 单测与 `tauri_upgrade_bridge`，保留查询计划、SQL 次数和推荐对照结果。本规格结束后运行[全量检查](../../executor.md#test-commands)。
- **完成条件与交接**　新建与升级结构一致。13、14 复用事务约定，29、30 使用优化后的基线，40 单独升级图标元数据。

将结果、环境和未验证项写入对应工单的 `## Comments`。按总计划继续 [S04 · GPUI 主线程与本地库事务](../04-ui-and-transactions/spec.md)。
