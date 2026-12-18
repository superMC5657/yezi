# Issue 42 · 安装目录切换、持久提交与崩溃恢复

Status: ready-for-agent
Blocked by: 13, 14

[S13 · 安装恢复、扫描与错误分类](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [13](../../04-ui-and-transactions/issues/13-eliminate-fs-io-in-db-transactions.md)（S04）、[14](../../04-ui-and-transactions/issues/14-local-library-transactions.md)（S04）。直接后续为 [43](43-installer-async-blocking-offload.md)。

## 目标与复现输入

1. `crates/yezi-desktop/src/installer/engine.rs`（2,192 行）三个核心函数合计 1,410 行，`InstallStrategy` 8 个变体的分发散落在 4 个不同位置（下载前 `NodePmUpgrade`、`execute_plan` 前 `single_file`、`execute_plan` 前 Linux `.deb`、`execute_plan` 内其余策略），无法在单一 `match` 中穷举验证；
2. `engine.rs:944-1149` 在目录切换（`publish_directory` / `bundle::publish`）之后才执行多项可失败 proof 校验与 `db.durable` 乐观锁写入：若任一步失败，新文件已生效而 DB 停在旧版且 `.yezi-portable-recovery-*` 备份目录孤立残留；
3. `engine.rs:1151-1182` Windows 桌面快捷方式在事务提交后创建，失败会遗留未入账 `.lnk`。

## 生产入口

- `crates/yezi-desktop/src/installer/{engine.rs,plan.rs,portable.rs,bundle.rs,single_file.rs,node_pm.rs}`
- `crates/yezi-core/src/installer_e2e_tests.rs`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 沿用当前策略分发，明确哪些策略能原子回滚。外部包管理器保留现有授权与恢复流程。
2. 落地明确两阶段提交与回滚闭环：
   - `prepare()`：在切换任何 live 目录前完成 staging 解压、PE/Mach-O/ELF 检查、全部 proof 哈希与签名验证；
   - `commit()`：DB journal 标记 `Committing` → 原子切换 live 目录（记录备份位置）→ 写 DB `durable` `Committed`（校验 `installation_revision`）；
   - `rollback()`：确认未提交且仍持有目标版本时执行备份目录原子换回，恢复成功后清理 `.yezi-portable-recovery-*` 孤儿目录，确保磁盘与 DB 恢复一致；
   - 将计划创建的 Windows 快捷方式路径提前写入 journal，提交/卸载/回滚均可可靠追踪与清理。
3. 回滚失败保留 journal 与备份，重启可幂等恢复。提交结果不明确时先核对持久状态与 revision，禁止覆盖并发写入。

## 实施验收清单

- [ ] 覆盖切换前、切换后、持久提交后崩溃及回滚失败。恢复重跑不会误删备份、用户文件或其他安装版本。
- [ ] 新增故障注入回滚测试：便携版升级完成 `publish_directory` 后注入并发 revision 冲突令 `db.durable` 失败，验证 `rollback()` 自动将原版本目录换回、旧程序可运行且无残留 `.yezi-portable-recovery-*` 孤儿目录。
- [ ] 新增快捷方式记账测试：快捷方式路径在创建前已记入 journal，回滚或卸载时被清理。
- [ ] `cargo test --locked -p yezi-desktop --lib -- installer::`、`cargo test --locked -p yezi-core --lib -- installer_e2e_tests` 全绿。

## 边界与交付

不改变用户可见安装策略、外部包管理器拦截策略与授权门禁语义。

## Comments
