# Issue 01 · 固定审查复现样例和隔离测试边界

Status: resolved
Blocked by: none

[规格](../spec.md) · [执行计划与追踪表](../execution-plan.md)

范围覆盖全部审查项的测试入口，修复责任见追踪表。

## 目标

让缺陷可以在无真实软件、无系统配置变更的环境稳定复现。先准备公共夹具，按追踪表在各主责工单开始前补齐特定反例。

## 入口与实施

- 从 `crates/yezi-core/src/installer_e2e_tests.rs`、`crates/yezi-desktop/src/installer/{uninstall.rs,leftovers/windows.rs,managed_tests.rs}` 和 `crates/yezi-core/tests/tauri_upgrade_bridge.rs` 建立现有断言清单。重点检查 `e2e_jbgit_single_exe_update_in_shared_bin_and_uninstall_guard` 与 `external_inplace_never_deletes_external_files_even_with_portable_method`。将发现源和启动器注入为确定夹具，禁止落回真实注册表、开始菜单或系统卸载器。
- 使用临时 data/cache/log/portable 目录、受控桌面、临时 SQLite、独立的 CoreRuntime。禁用协议注册、后台联网与全局日志。通过单独的测试进程或依赖注入隔离环境变量。构造同库双 Runtime 和独立通道双库。用屏障控制重扫、写回、授权和阻塞线程的顺序。
- 复用本地 Release 服务和合成 PE。补齐 ZIP、tar.gz、裸 Unix 文件、真实结构的 .lnk、可等待的测试子进程。给模拟回收、授权、包查询及外部启动器记录调用次数和目标，未预期的真实调用立即失败。
- 在临时库注入写失败，分别覆盖首次历史写入、删除提交后登记和恢复后扫描失效。真实注册表用随机测试键，确认新建后才获得清理权限。保留测试专用析构清理。隔离失败时终止该测试，不扩大清理范围。

## 验收

- [ ] 能在修复前重建同名异路径卸载器误选、目录名碰撞、目标消失的快捷方式、混入 CMD、冲突注册表键、旧确认操作新实例和跨 Runtime 重扫。对照原审查，记录失败的是哪条保护断言。
- [ ] 能分别注入 P1-05、P2-06、P2-07 的失败，区分真实 OS 变化、DB 状态和 UI 可见结果。损坏 manifest 或 .reg 的拒绝测试保证目标键事先不存在。
- [ ] 每个反例有正常路径对照，拒绝用例检查兄弟文件完整、无意外子进程和无越界写入。无真实用户文件、注册表或包管理器副作用。
- [ ] 工单 01 可在公共夹具与初始复现完成后结束。反例与对应修复一起落地，不提交永久忽略、期望错误行为成功或削弱既有断言的测试。

## Comments

- 复用 TestInstallerHost、临时 SQLite / 安装目录、本地 Release 和合成 PE。官方入口改为由运行宿主明确提供；测试桩默认没有系统发现源，Windows 测试只能使用临时 helper。后续专项反例随修复提交。
- Dot Linux：`cargo test --locked -p yezi-desktop external_inplace_never_deletes_external_files_even_with_portable_method` 1/1，兄弟文件保留。P2-13 的 `damaged_history_does_not_hide_other_backups` 在原实现复现 EOF 导致整页失败，归入 02。未执行 Windows 原生用例。
