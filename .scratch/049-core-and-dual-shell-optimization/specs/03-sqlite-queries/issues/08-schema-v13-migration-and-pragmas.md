# Issue 08 · 修复 v11 迁移提前返回并落地 Schema v13 索引与 PRAGMA

Status: resolved
Blocked by: none

[S03 · 旧库迁移、查询与推荐](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [09](09-statement-cache-and-lower-index-fix.md)、[29](../../09-performance-evaluation/issues/29-db-concurrency-evaluation.md)（S09）、[40](../../12-assets-and-caches/issues/40-core-icon-tone-persistence.md)（S12）。

## 目标与复现输入

1. `crates/yezi-db/src/schema.rs:535-540` 在 `for v in version..CURRENT_USER_VERSION` 循环内对 `11 =>` 使用了 `return self.with_immediate_transaction(...)`，导致新增 v12→v13 迁移时从 ≤v11 升级的用户会直接跳过 v13；
2. `crates/yezi-db/src/lib.rs:265-269` 丢弃了 PRAGMA 执行错误且未开启 `PRAGMA foreign_keys = ON`（尽管 `installer_v12.sql:63` 声明了 `ON DELETE CASCADE`），也未配置 `cache_size` / `temp_store`；
3. `api_etag_cache(last_checked_at)`、`user_repo_signals(relation)`、`lifecycle_operations(app_id, kind, status)`、`catalog_apps(source_url)`、`user_feed_feedback(created_at)` 均缺少索引，且 `app_details.app_id` 未统一小写；
4. `lib.rs:166-169` 的 `with_immediate_transaction` 在每笔写事务（即使与 `installed_apps` 无关）都无条件克隆 `self.inventory`。

## 生产入口

- `crates/yezi-db/src/schema.rs:515-560`、`crates/yezi-db/src/schema_tests.rs`
- `crates/yezi-db/src/lib.rs:46-52,165-189,263-283`
- `crates/yezi-db/src/apps.rs:1-40`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 修复 `schema.rs:535-540`：移除 `return`，将 `11 =>` 抽为 `self.migrate_v11_to_v12()?`（写版本 `12`），保证循环能顺畅执行到 `CURRENT_USER_VERSION = 13`。
2. 实现幂等事务迁移 `migrate_v12_to_v13()`：
   - 归一化 `app_details.app_id` 为小写（存在大小写冲突时按 `updated_at DESC, rowid DESC` 保留最新一行后删除旧重复行）；
   - 为 `api_etag_cache` 增加 `repo_id TEXT` 列（列不存在时 `ALTER TABLE`）并按 GitHub/Forge 端点规则回填历史行；
   - 创建 6 组索引：`idx_api_etag_last_checked`、`idx_api_etag_repo_id`、`idx_user_repo_signals_relation`、`idx_lifecycle_ops_app_kind_status`、`idx_catalog_apps_source_url`、`idx_user_feed_feedback_created`；
   - 同步在全新建表 DDL 中包含上述列与索引，确保冷建表与升级库 Schema 完全同构。
3. 在 `Database::open` 与 `open_in_memory` 中显式处理 PRAGMA 错误（记录诊断或返回错误），启用 `PRAGMA foreign_keys = ON; PRAGMA cache_size = -16000; PRAGMA temp_store = MEMORY;`（验证既有测试全部满足外键约束，如发现孤儿测试夹具一并修正）。
4. 优化 `Inventory` 事务回滚：改为脏标记/按需快照（仅当事务内调用了 `Inventory` 写路径时才克隆回滚副本），常态写事务零 `HashSet` 克隆。

迁移按实际版本逐步盖章，先补列再建依赖新列的索引，失败回滚且重开可重试。为 40 的图标元数据保留独立后续版本。库存回滚快照必须覆盖 `revision` 与 `missing`，多连接共享策略由 29 验证。

## 实施验收清单

- [x] 新增迁移回归测试：从 v10/v11 模拟旧库（含混合大小写重复 `app_details.app_id` 与历史 `api_etag_cache` 行）连续升级至 v13，验证 `user_version == 13`、全部 6 组索引存在、冲突行保留最新且全小写、`repo_id` 正确回填。
- [x] 全新建库与旧库升级至 v13 的表/列/索引结构一致。
- [x] `PRAGMA foreign_keys` 返回 `1`，`ON DELETE CASCADE` 实测生效。
- [x] `cargo test --locked -p yezi-db --lib` 与 `cargo test --locked -p yezi-core --test tauri_upgrade_bridge` 全绿。
- [x] 对照新建、旧库升级、重复打开与中途失败重试。真实数据量下保存查询计划与写入开销，逐连接校验 PRAGMA。

## 边界与交付

仅变更 Schema、PRAGMA 与事务克隆策略，查询改写留给 09。

## Comments

- 基线 `78bd06c8`：v11 分支在循环内直接返回；实际表以 `cached_at` 表示详情缓存更新时间，没有 `updated_at` 列。v13 按 `cached_at DESC, rowid DESC` 取胜者并按模型的 Unicode 小写规则规范键。
- Dot Linux / Python SQLite 3.55：修改前取 LRU 前 100 项为全表扫描 + 临时排序；变更后走 `idx_api_etag_last_checked` 索引有序扫描，无临时排序。内存 SQL 对照：每库同一事务插入 3,000 个不同的仓库端点（即生产缓存上限，v13 同写规范键），旧/新 DDL 交替 31 组：旧 p50 4.01 ms [3.58,4.98]；新 p50 6.31 ms [5.78,8.29]。索引改善读计划但增加写开销；不是磁盘或端到端启动耗时。
- 真实脱敏 v9 SQL 与新库按列、默认值、主键、索引目标/顺序分别比较 350 条，一致（Python SQLite，非 Rust 启动证明）。Rust 回归覆盖 v10/v11 磁盘开库、v13 创建最后一个索引失败后的 DDL/数据/版本回滚与重试、外键直接级联、库存隐藏集与修订回滚；Cargo 结果待补，不提前结票。

- Dot Linux，Rust 1.100.1，`cargo test --locked -p yezi-db --lib`：123 passed / 0 failed / 0 ignored / 0 filtered。真实 Database::open 跑通 v10/v11→13、重复打开、最后索引失败留在 v12 再重试成功；内存与磁盘连接 PRAGMA、独立级联、库存回滚和无关事务不复制 HashSet 均通过。另候 `tauri_upgrade_bridge`。

- 同一工作树 `cargo test --locked -p yezi-core --test tauri_upgrade_bridge`：5 passed / 0 failed / 0 ignored / 0 filtered。核心运行时从脱敏 Tauri v9、两种 v10 布局启动并保留数据；检查终点 v13。08 定向门禁齐，下一张 09 可开始。

- 独立实施提交：`00463397`。
