# Issue 30 · 分别评估目录快照与 EventHub 热路径

Status: ready-for-agent
Blocked by: 02, 11, 14, 15, 19

[S09 · 数据库、目录与事件性能评估](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

评估工单。直接前置为 [02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）、[11](../../03-sqlite-queries/issues/11-recommend-text-and-featured-hotpath.md)（S03）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）。直接后续为 [47](../../14-conditional-rollout/issues/47-catalog-snapshot.md)（S14）、[48](../../14-conditional-rollout/issues/48-eventhub-optimization.md)（S14）。

## 目标与复现输入

独立验证目录读锁与事件复制是否构成瓶颈。

## 生产入口

`crates/yezi-catalog/src/github/catalog_service/`、`crates/yezi-net/src/events.rs`、`crates/yezi-core/src/event_stream.rs` 和两壳回归夹具。

## 实施范围

1. 大小两组目录并发搜索、相似推荐和同步，比较短锁发布与不可变快照。先单独量化预小写、Top-K 和内存占用，再测 ArcSwap 的额外收益。
2. 用实际进度/图标流量、少量大更新、单及多订阅者，分别测事件复制、锁等待、分配和 Lagged 恢复。独立比较非信号快速路径、共享载荷和原子计数。验证订阅与标记的线性化。
3. 采用与 29 相同的配对测量方法，预热后至少五轮，不依赖数据库选型，各自写明预设阈值。只启用有独立增益且结果等价的改造。

## 实施验收清单

- [ ] 记录搜索与事件 p95、内存、负载、重复轮次与误差。验证目录修订、排序、持续滞后和补发行为。
- [ ] Comments 分别写 `Catalog: adopt` / `Catalog: keep`、`EventHub: adopt` / `EventHub: keep`，列出通过的子项与证据。

## 边界与交付

没有实测收益或正确性证明时选 keep，保留生产实现。

## Comments
