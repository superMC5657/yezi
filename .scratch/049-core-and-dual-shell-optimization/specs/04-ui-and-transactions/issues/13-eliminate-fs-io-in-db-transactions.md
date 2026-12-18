# Issue 13 · 根除 DB 事务与连接持有期间的同步文件系统 I/O

Status: resolved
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

- [x] `detail_service.rs` 的 写事务闭包内零 `std::fs` / `icons::find_cached_icon_by_url` 调用。
- [x] `icons/service.rs` 全部同步磁盘读/探/建目录操作均在 `spawn_blocking` 执行且与数据库锁解耦。
- [x] `enforce_asset_quota_lru` 的 DB 写事务内零 `std::fs` 调用；新增单测验证淘汰列表正确且磁盘文件在事务外删除。
- [x] `cargo test --locked -p yezi-db --lib`、`cargo test --locked -p yezi-catalog --lib` 全绿。
- [x] 覆盖并发替换、删除失败后重试及事务回滚不删文件。

## 边界与交付

保持图标缓存、SWR 回退与资产 LRU 配额语义完全不变。

## Comments

- 修改前（Linux 云端，HEAD `0e303a65`）：对照生产入口，确认 GitHub 详情的同步文件探测在 `in_write_scope` 中，图标分流同时持共享 DB guard 执行磁盘探测及校验，资产运行期虽预扫描但仍在 `db.lock()` 下逐文件 stat/unlink，并吞掉删除元数据的 SQL 错误。未将静态检查当作锁耗时测量。
- 实施：详情在事务前阻塞池探测，再在事务中按当前选中 URL 与空缓存字段接纳结果；图标分流先只读 DB 元数据、无连接锁地读文件，再用当前元数据/图标行做条件回填。静态资产文件扫描一次、SQLite 单事务计算并提交 LRU 名单、释放连接锁后才核验同一文件身份并删除。受管理的写盘发布与淘汰按进程内发布锁串行，Unix 比较 dev/inode/ctime，其他平台比较创建/修改时间和文件尺寸；扫描和删除拒绝链接目录。暂态失败在本进程后续清扫时至多重试一次/文件/轮，可在配额已正常时继续处理；不许因事务失败开始删除，不承诺任意外部进程在 stat 与 unlink 之间篡改路径的原子保证。
- 新增回归覆盖 SQL 触发器注入回滚、计划完成但尚未触碰磁盘、同路径后来替换、链接目录替换、允许 DB 在删盘阶段继续读取、磁盘删除失败后重新清扫、较晚图标与详情回填不覆盖新状态。当前仅格式与差异检查通过；两个 Rust 套件已启动，正在等统一 target 构建锁。
- 首轮 `cargo test --locked -p yezi-db --lib`：132 通过、1 失败，三个新增 DB 用例和原 LRU 用例均通过；唯一失败是同一工作树中工单 10 的 v14 migration 夹具已含 v14 表却重置 `user_version=12`。已由 10 修复夹具，待取同一最新树全量复测。Catalog 串行命令已投递，等待工作区编译锁。
- 直接运行同树、`9:50:11` Cargo 构建产出的 Catalog 测试二进制（SHA-256 `b7caa5c3403e03f143f3f02e79eb808cfc0660acfecb22e5b36badea511247df`）：455 通过、1 失败，含 13 的全部三个 Catalog 回归通过。唯一失败是同步实现中的工单 10 损坏目录快照仍输出旧 ETag；以该二进制单例复现，待 10 修复后全量复测。未将这一次当整套通过。
- 工单 10 修复受影响夹具后，同一工作树实际 `cargo test --locked -p yezi-db --lib` 复测 133/133，三个 quota 新测试及原 LRU 都通过。之前共享 Catalog Cargo 复跑被正在编辑的 32 Net executor 缺少 Future 导入阻断；并行独立验证树基于 `1095f2c3` 只叠 13 源与测试，已进入受控 Catalog 构建队列。
- 最终组合（10 + 13，Linux 云端）：实际 `cargo test --locked -p yezi-db --lib` 133/133，`cargo test --locked -p yezi-catalog --lib` 456/456，两条命令退出 0。此前的 affinity 旧迁移夹具与失效目录 ETag 测试都已修复并通过，13 的六个新增 DB/Catalog 回归均通过。1095f2c3 的旧冻结目录尝试共用 target 时编译器读到不含 AssetFile 的 DB 依赖，未算通过；采用更新的实际组合结果。未做 Windows/macOS 原生或独立磁盘耗时实测。
- 实施提交：`c36c0d8e`。另在专用 Cargo 目录独立复验：DB 133/133、Catalog 456/456。
