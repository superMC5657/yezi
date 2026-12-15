# Issue 05 · 原位升级单文件，保留命令名并在失败时回滚

Status: ready-for-agent
Blocked by: 04

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

需求来自单文件应用生命周期，验收样例见规格第 3 节。

## 目标

升级由原安装实例决定落点。外部纳管和 YeZi 自管的单文件均可保留用户的路径和文件名。

## 入口与实施

- 阅读 `crates/yezi-desktop/src/installer/plan.rs` 的 `inspect_existing_layout`、`select_asset_for_plan`、`build_install_plan`，以及 `inplace.rs` 的 `resolve_safe_file_target`、`atomic_swap_file_with`、`collect_staging_files_and_check_deps`、`pick_matching_binary`。串起 `engine.rs` 和 `crates/yezi-core/src/installer_e2e_tests.rs`。
- 区分安装布局和下载格式。上次从 ZIP 提取单文件，本次仍按单文件布局升级。自动和显式选包都要复核布局，拒绝静默切换成安装器或丢弃新引入的运行库。对已是目录的 Herdr 保持整套依赖一致。外部包管理器优先采用原策略，不能直接改写其 shim。
- 更新前验证原路径、实际入口、文件 ID、摘要、预期世代及权限。旧记录从未存过落盘摘要时，先按独立受控纳管流程补证。外部手动替换、同内容不同对象或真实路径变化都使原批准失效。用户改名场景通过明确选择绑定目标，下载资产名不得反向覆盖命令名。
- 复用同卷暂存和受控替换。提交前复核，提交后核实内容、可执行性与位置，条件写入新摘要和世代。旧副本保留至持久化成功。写入失败且能证明目标仍是本次新版本时恢复旧版，否则保留恢复副本并提示待核对。占用时有限重试，不终止用户进程。
- 升级不能悄然提高删除权限。路径、启动偏好及用户 PATH 不变，旧删除票失效。保留版本锁、跳过版本、取消下载、无校验资产批准与更新结果刷新语义。

## 验收

- [ ] `D:\bin\jg.exe` 和 `~/.local/bin/jg` 均能从裸文件升级为归档内单程序并再次升级。兄弟 rg、用户配置与 PATH 保持原样，不产生第二份安装。
- [ ] 覆盖两个同名候选、隐藏依赖、单文件变运行库目录、归档枚举错误、用户手动修改、目标被占用或替换。失败时未覆盖未知对象。
- [ ] 在暂存、交换、DB 变更、清理旧副本各阶段注入失败，重启后可核对或恢复。校验失败、取消与旧凭据重放时不改原安装。
- [ ] 保留 `e2e_jbgit_single_exe_update_from_zip_in_shared_bin` 对精确路径、相邻文件、文档和重复副本的断言，并补同路径改名与双端升级结果。

## Comments

- Linux Dot，`e2e_single_file_renamed_upgrade_rollback_and_retry` 在持久化处注入 SQLite 失败，修复前重读共享目录中的 `jg.exe` 得到 NotFound；修复后原对象可恢复，重试成功并保留实例、递增世代。另测已单独绑定的外部原位 EXE、ZIP 更新，拒绝未绑定、同内容换对象、依赖新增、重名、大小写碰撞和安装器。命令及结果见 04 同批 10 项。
- 执行前记录旧凭据及恢复位置；同卷暂存和无覆盖分步重命名，两步之间崩溃需查日志核对，未声明无间隙的原子交换。未实测真实占用、断电、原生 Windows/macOS 及所有清理故障点；仍需按平台矩阵补验。
