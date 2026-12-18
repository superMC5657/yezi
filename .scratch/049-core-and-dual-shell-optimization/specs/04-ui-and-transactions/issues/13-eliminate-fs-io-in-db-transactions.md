# Issue 13 · 根除 DB 事务与连接持有期间的同步文件系统 I/O

Status: ready-for-agent
Blocked by: 09

[S04 · GPUI 主线程与本地库事务](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [09](../../03-sqlite-queries/issues/09-statement-cache-and-lower-index-fix.md)（S03）。直接后续为 [14](14-local-library-transactions.md)、[29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[37](../../11-runtime-lifecycle/issues/37-periodic-cache-maintenance.md)（S11）、[38](../../12-assets-and-caches/issues/38-tauri-yezi-asset-protocol-and-csp.md)（S12）、[40](../../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）、[42](../../13-installer-reliability/issues/42-installer-recovery.md)（S13）。

## 目标与复现输入

以下三处文件访问会延长持锁时间：
1. `repositories/detail_service.rs:767-772,879-914`：`stage_detail_icon_cycle` 在 `BEGIN IMMEDIATE` 写事务内调用 `find_cached_icon_by_url` 同步探测磁盘图标文件；
2. `icons/service.rs:250-275,460-468`：在 DB 访问期间调用 `load_split_cached_path` 循环探测最多 11 种扩展名并执行 `std::fs::read`；
3. `yezi-db/src/cache.rs:598-608,638`：`enforce_asset_quota_lru_scanned` 在持有 DB 写连接期间循环调用 `std::fs::metadata` 与 `std::fs::remove_file`。
同时 `icons/service.rs:205,531,582,604,618,654-658,686,692,739,765` 的独立同步 `std::fs` 调用也需离出 Tokio 异步工作线程。

## 生产入口

- `crates/yezi-catalog/src/repositories/detail_service.rs:760-795,865-930`
- `crates/yezi-catalog/src/icons/{service.rs:200-770,cache.rs:170-250}`
- `crates/yezi-db/src/cache.rs:545-645`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 重构 `detail_service.rs::stage_detail_icon_cycle`：在进入写事务 之前先通过 `tokio::task::spawn_blocking` 完成 `find_cached_icon_by_url(&icons_dir, &sel)` 探测，将探测结果作为纯数据传入写事务。
2. 重构 `icons/service.rs`：所有 DB 元数据读取完成并释放数据库锁后，再在 `tokio::task::spawn_blocking` 中执行磁盘文件存在性、时效检查与读取（彻底分离 DB 与 FS）。
3. 重构 `yezi-db/src/cache.rs::enforce_asset_quota_lru` 为三阶段管线：
   - 阶段 1（锁外阻塞线程）：扫描目录获取 `(path, size, mtime)`；
   - 阶段 2（数据库单事务）：按 LRU 计算淘汰清单、删除 SQLite 元数据行并返回待删 `Vec<PathBuf>`；
   - 阶段 3（锁外阻塞线程）：执行 `std::fs::remove_file` 清理磁盘文件。

锁外删除前验证文件身份与缓存世代，不能误删扫描后同名重建的文件。

## 实施验收清单

- [ ] `detail_service.rs` 的 写事务闭包内零 `std::fs` / `icons::find_cached_icon_by_url` 调用。
- [ ] `icons/service.rs` 全部同步磁盘读/探/建目录操作均在 `spawn_blocking` 执行且与数据库锁解耦。
- [ ] `enforce_asset_quota_lru` 的 DB 写事务内零 `std::fs` 调用；新增单测验证淘汰列表正确且磁盘文件在事务外删除。
- [ ] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-catalog --lib` 全绿。
- [ ] 覆盖并发替换、删除失败后重试及事务回滚不删文件。

## 边界与交付

保持图标缓存、SWR 回退与资产 LRU 配额语义完全不变。

## Comments
