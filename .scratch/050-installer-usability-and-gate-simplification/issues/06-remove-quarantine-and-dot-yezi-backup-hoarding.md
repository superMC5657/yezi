# Issue 06: 拆除卸载进 `.yezi` 隔离区与升级永久备份囤积

Status: ready-for-agent
Blocked by: 04, 05

## 背景与痛点

047 引入并在 048/049 持续扩张了一套“私有隔离区（`quarantine/`）+ 升级旧版永久留存（`.yezi-*-recovery-*`）+ 卸载历史二次删备份”的机制，在真实日常使用中带来极大困扰：

1. **卸载根本不释放空间，全搬进 `.yezi` / `<data_dir>/quarantine/`**：
   - `review.rs::Operation::isolate` / `isolate_bundle` 与 `protected.rs::private_root` 在卸载便携目录、单文件、AppImage、macOS `.app` 甚至桌面快捷方式（`uninstall.rs::cleanup_desktop_shortcuts` → `quarantine/shortcut-<op>/shortcut.lnk`）时，全部将文件挪入 `<installer_data_dir>/quarantine/<op_id>/` 永久囤积；
   - Windows 残留清理（`leftovers/windows.rs`）同样把残留目录搬进 `<data_dir>/backups/quarantine/`，用户必须再跑去「设置 → 存储 → 卸载历史」二次点击“删除备份”并再次走确认流程，磁盘空间才会真正释放。
2. **跨盘卸载直接报错失败**：
   - `protected.rs::relocate` 强制要求同卷 `rename`（`Never fall back to copy + delete`）。在 Windows 上用户把应用装在 `D:\`、`E:\` 或自定义便携盘，而 YeZi 数据目录在 `C:\`，只要执行卸载或残留清理就会直接因为跨卷无法移动进 `quarantine/` 而失败。
3. **每次升级都在旁边永久留下一堆 `.yezi-*-recovery-*` 隐藏垃圾目录**：
   - `portable.rs`（`.yezi-portable-recovery-*`）、`inplace.rs`（`.yezi-overlay-recovery-*`）、`bundle.rs`（`.yezi-bundle-recovery-*`）、`platform/linux.rs`（`.yezi-appimage-recovery-*`）、`single_file.rs`（`.yezi-*`）和 `publication.rs`（`.yezi-install-rejected-*` / 桌面 `.yezi-rejected-*.lnk`）在升级成功后**不再清理旧版本备份**，而是永久滞留在用户磁盘目录旁并登记进 `uninstall_history`，导致用户每升级一次就多出几百 MB 的 `.yezi-*` 隐藏残留。
4. **维护复杂度与状态机负担极高**：
   - 为伺候 `quarantine/` 和 `previous` 备份，系统维护了一整套 `quarantined` / `quarantine_pending` / `restoring` / `exported` / `delete_backup` / `restore_backup` 账本与双壳 UI 状态。

## 修改范围

- `crates/yezi-desktop/src/installer/review.rs`
- `crates/yezi-desktop/src/installer/protected.rs`
- `crates/yezi-desktop/src/installer/uninstall.rs`
- `crates/yezi-desktop/src/installer/actions.rs`
- `crates/yezi-desktop/src/installer/recovery.rs`
- `crates/yezi-desktop/src/installer/startup.rs`
- `crates/yezi-desktop/src/installer/publication.rs`
- `crates/yezi-desktop/src/installer/portable.rs`
- `crates/yezi-desktop/src/installer/inplace.rs`
- `crates/yezi-desktop/src/installer/single_file.rs`
- `crates/yezi-desktop/src/installer/bundle.rs`
- `crates/yezi-desktop/src/installer/platform/linux.rs`
- `crates/yezi-desktop/src/installer/leftovers.rs`
- `crates/yezi-desktop/src/installer/leftovers/windows.rs`
- `crates/yezi-desktop/src/installer/leftovers/files.rs`
- `crates/yezi-core/src/services/installer_uninstall.rs`

## 实施要求

1. **卸载彻底取消搬入 `.yezi` / `quarantine/`，改为直接清理（或移入 OS 原生回收站）**：
   - 卸载 `YeziPortable` 便携目录、自管单文件、自管 AppImage、自管 macOS `.app` 及自建桌面快捷方式时，**不再调用 `Operation::isolate` / `isolate_bundle` 搬进 `<data_dir>/quarantine/`**；
   - 改为在完成安全边界检查（目标属 YeZi 受管路径、目标自身非符号链接/联接）后直接删除目标文件/清单文件与空目录（或按平台原生回收站能力移入系统回收站/废纸篓，由系统统一管理空间，**不再自建 YeZi 私有隔离区**）；
   - 卸载完成后磁盘空间立即释放，跨盘（`D:\` / `E:\` / 外接盘）100% 畅通，无跨卷 `rename` 失败。
2. **升级临时备份恢复“用完即删”原则，杜绝永久 `.yezi-*-recovery-*` 残留**：
   - 便携目录、外部专属目录、单文件、AppImage、macOS `.app` 升级切换期间，仍保留同级临时 `.bak` / 暂存目录用于**切换失败时的即时原子回滚**；
   - **一旦新版本切换成功并完成数据库落库，立即删除临时旧版备份**，不再把旧版本永久留存在安装目录旁或登记为长期 `previous` 备份记录；
   - 取消在用户桌面残留 `.yezi-rejected-*.lnk` 的行为（失败时直接清理暂存快捷方式即可）。
3. **Windows 残留清理取消搬入 `backups/quarantine/`**：
   - 用户在卸载后显式勾选的残留目录直接删除（或移入 Windows 回收站），不再搬入 `<data_dir>/backups/quarantine/` 永久囤积；
   - 如仍保留残留清理中的注册表导出，保持轻量或按需可选，不再强制要求用户事后再到设置页二次删备份。
4. **简化/收敛 `uninstall_history` 与历史遗留隔离区清理**：
   - 移除 `Operation::isolate`、`protected::private_root` 的新建隔离目录路径与复杂 `quarantined` / `quarantine_pending` 终态流转；
   - 对旧版本 YeZi 已经遗留在 `<data_dir>/quarantine/` 和 `<data_dir>/backups/quarantine/` 中的历史垃圾文件，保留可读清理能力（在设置页或启动维护中允许用户一键清空旧隔离目录，释放历史被占用的磁盘空间）；
   - 常规卸载仅保留轻量操作日志（或干净移除记录），不再制造“卸载完还要去卸载历史删备份”的二段式操作。

## 验收标准

- [ ] 在 Windows `D:\`（与 `C:\` 数据目录不同卷）安装并卸载 YeZi 便携应用与单文件应用，卸载直接成功，无跨卷报错，且 `<data_dir>/quarantine/` 不产生任何新目录或文件。
- [ ] 卸载便携应用、单文件、AppImage、macOS `.app` 和桌面快捷方式后，磁盘空间立即可用，不进入 `.yezi` / `quarantine/`。
- [ ] 升级便携应用、单文件、AppImage 或 `.app` 成功后，原目录旁不残留 `.yezi-*-recovery-*` / `.yezi-install-rejected-*` 目录，桌面不残留 `.yezi-rejected-*.lnk`；注入替换失败时仍能自动原子回滚恢复旧版本。
- [ ] 残留目录清理不再搬入 `backups/quarantine/`，卸载完成后无需二次手动删除备份。
- [ ] 定向测试通过：`cargo test --locked -p yezi-desktop --lib -- installer::uninstall installer::portable installer::publication installer::leftovers`、`cargo test --locked -p yezi-core --lib -- installer_e2e`。

## Comments
