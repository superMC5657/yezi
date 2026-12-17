# 048 / S03 · deb 版本、外部盘点与 Orca 身份

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

让已安装版本、更新判定和系统实际状态保持一致。确保同名产品不会互相接管。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [10 · 分开比较包版本、展示版本和已部署 Release](issues/10-deb-release-version.md) | [03](../01-deb-install/issues/03-deb-variant.md)（S01）、[07](../02-deb-recovery/issues/07-deb-install-recovery.md)（S02） | P1-05 · 部署后检查两次不循环，真正的 revision 或正式版更新不漏报。 |
| [11 · 让外部升级、重装、卸载和路径迁移正确反映到盘点](issues/11-deb-inventory.md) | [09](../02-deb-recovery/issues/09-deb-repair.md)（S02）、[10](issues/10-deb-release-version.md) | P1-06 · 外部升到 3.0.0 后版本同步，旧卸载预览失效且有重新核对路径。 |
| [12 · 让导入的 Orca IDE 与 GNOME Orca 保持独立](issues/12-orca-import.md) | [11](issues/11-deb-inventory.md) | P2-03 · 扫描导入的 Orca IDE 失去入口后不接管 GNOME Orca。 |

## 生产入口

`services/updates_check.rs`、`services/scanner.rs`、`managed.rs`、`deb.rs` 与 `yezi-db/src/apps.rs`。同时核对在线精选收录库输入和离线种子。

## 实施顺序与边界

1. 10 分别记录原始 Debian 版本、展示版本与已核实的 Release 和资产摘要。覆盖 epoch、revision、预发布和日期标签。重复刷新不循环提示，真实新版仍可检测。检查 ETag、缓存和迟到写回，尊重锁定、隐藏和跳过规则。
2. 11 按实际包身份批量盘点。验证外部升到 3.0.0、同版本重装、换路径、卸载重装与原路径被复用。失效的预览不能沿用。保留用户主动取消纳管的决定，区分暂时查不到与确实缺失。
3. 12 经两个壳的真实扫描导入参数验证 stablyai/orca。区分 orca-ide 的 GUI、CLI 和 GNOME Orca，另测一组四种标识均不相同的应用。

## 验收与交接

- **验证方式**　`cargo test --locked -p yezi-scanner --lib` 和 `cargo test --locked -p yezi-core --lib`。控制 PATH 中的同名程序，核对真实 SQLite 更新结果。
- **完成条件**　逐单通过实施验收。在隔离根完成安装后做两次更新检查，再让旧检查在新版落库后返回。两壳版本、更新判定和可用动作一致。IDE 失去入口时 GNOME 的启动、更新和卸载次数均为零。
- **交接内容**　汇总 01–12 的隔离回归结果和待核对项，供 [S10 的 35](../10-native/spec.md#deb-tests) 提前验证 D1–D7。按[复测规则](../10-native/spec.md#retest)核对最终候选。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S04 · 下载取消、超时与完整性终态](../04-downloads/spec.md)。
