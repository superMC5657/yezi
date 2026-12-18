# Issue 42 · 安装目录切换、持久提交与崩溃恢复

Status: resolved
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

- [x] 覆盖切换前、切换后、持久提交后崩溃及回滚失败。恢复重跑不会误删备份、用户文件或其他安装版本。
- [x] 新增故障注入回滚测试：便携版升级完成 `publish_directory` 后注入并发 revision 冲突令 `db.durable` 失败，验证 `rollback()` 自动将原版本目录换回、旧程序可运行且无残留 `.yezi-portable-recovery-*` 孤儿目录。
- [x] 新增快捷方式记账测试：快捷方式路径在创建前已记入 journal，回滚或卸载时被清理。
- [x] `cargo test --locked -p yezi-desktop --lib -- installer::`、`cargo test --locked -p yezi-core --lib -- installer_e2e_tests` 全绿。

## 边界与交付

不改变用户可见安装策略、外部包管理器拦截策略与授权门禁语义。

## Comments


- 原始基线 `7da5e47e`，Dot 云 Linux：Desktop installer 349 通过、4 个原有忽略。基线只叠加测试观察点的红灯用同一个发布后冲突：新程序已上线，第二个持久 SQLite 连接推进安装修订号，原乐观锁拒绝提交，而旧程序未恢复（`42-baseline-real-conflict.log`，exit 101）。
- 便携目录、应用包及 AppImage 在已暂存、核验并绑定目标/备份身份后才写入持久切换记录。安装实例、修订号、正式回执及可选快捷方式和提交标记一起生效。提交结果不确定时先读持久标记、修订号及记录，不反推磁盘状态。仅文件与旧实例仍可证明匹配时自动回滚；恢复失败保留记录和原备份，不覆盖冲突位置。失败的已发布新版保留在带操作 ID 的隔离路径，不递归删除运行过的目录或进程打开的用户文件。成功升级留下的是有回执的可用旧版备份，不是孤儿目录。
- Linux 使用真实 ZIP、ELF、进程、磁盘、两条 SQLite 连接与全安装入口：安装第一版、实际发布新版后推进修订号、旧 ELF 恢复可运行，用户文件和第二连接的修订均保留，未留下 `.yezi-portable-recovery-*`。另证显式换目录重装保留旧路径，正常更换安装实例并计入删除/新增两次修订。
- 独立测试子进程以真实 SIGKILL 中断：持久意图后/切换前、旧目录停放后、新目录上线后、SQLite 提交后。重开同一数据库用生产 startup 入口连跑两次。真实目标占用导致 NOREPLACE 失败，另测新版新写用户文件的身份拒绝；不删除冲突项、保留原备份，清除测试障碍后重启恢复。Desktop installer 354 通过、4 个原有忽略（`42-desktop-production-final.log`）。
- 快捷方式：Linux 替身只替换 Windows COM 生成步骤；用真实普通文件、同卷无覆盖移动与持久 SQLite，分别在创建前、发布前从独立连接验证路径/凭据已持久化，回滚后不留快捷方式，提交后由实例绑定供既有卸载路径核对。Windows COM、真实 `.lnk` 创建/卸载、文件占用、ACL/UAC 和原生强杀未运行。
- Node/外部包管理器及安装器保留已有授权与观察/恢复；既有专用外部目录逐文件覆盖不宣称原子回滚，单文件沿用其专有租约与凭据。macOS 仅 Linux 应用包夹具；原生签名发布者连续性、DMG、授权窗口、两壳人工提示和物理掉电未验证。
- Core 公共安装集成入口：`cargo test --locked -p yezi-core --lib -- installer_e2e_tests`，59 通过、11 个原有忽略、144 个由工单指定过滤器排除，exit 0（`42-core-production-final.log`）。测试没有碰用户目录或用户现有应用。
- Windows GNU 交叉检查：使用云端隔离的 MinGW `cargo check --locked -p yezi-desktop --tests --target x86_64-pc-windows-gnu`，exit 0（`42-windows-cross-mingw.log`），只检查编译，不执行 Windows 程序。
- 冻结输入为 `7da5e47ebe54eb16103512cda129e63fb914bc7a` 加本工单源文件；逐文件哈希见 `42-frozen-overlay.sha256`。保留两条验收命令的退出码，不新增跳过项。
- 实现与关联验证提交：`bf8c785b`。
