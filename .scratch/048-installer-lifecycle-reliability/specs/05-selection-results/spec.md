# 048 / S05 · 跨平台选包、仅下载与安装结果

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

同一设备和安装实例得到一致的首选构建、可用动作及最终结果。只有下载能力时，用户仍能保存并定位文件。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [16 · 区分外部安装器退出、实际升级和等待重启](issues/16-external-outcome.md) | 无 | P1-12 · 无变化的成功退出不改版本，待重启不会再次打开安装器。 |
| [17 · 统一三平台构建资产的兼容性与自动选择](issues/17-asset-compatibility.md) | [03](../01-deb-install/issues/03-deb-variant.md)（S01）、[05](../01-deb-install/issues/05-install-capability.md)（S01） | 共享选包 |
| [18 · 让仅下载资产从 Release 一直可达下载目录](issues/18-download-only-formats.md) | [15](../04-downloads/issues/15-task-terminal.md)（S04）、[17](issues/17-asset-compatibility.md) | 仅下载分流 |

## 生产入口

`yezi-assets` 分类和排序 → `yezi-catalog` 的原始 Release 及缓存自愈 → `plan.rs` 与 `download.rs` → `engine.rs` 和各平台执行结果。

## 实施顺序与边界

1. 16 独立处理系统安装器退出和真实变更。保留无变化、证据不足、等待重启、取消与已生效的差异。无版本资源但有可靠变化时仍支持成功。使用 [S02 的记账结果表](../02-deb-recovery/spec.md#reconciliation) 核对效果。
2. 17 复用 03、05，优先选择兼容的产品、运行环境和原有布局。覆盖不同架构、变体、显式文件消失、重试和缓存刷新。文件名只作线索，最终执行仍需文件及产品身份。
3. 18 区分可展示下载与可安装。7z、RAR、tar.bz2 和跨平台资产走仅下载，不把校验清单或源码当安装候选。Windows 有对应能力时保留 MSIXBundle 系统安装。

## 验收与交接

- **验证方式**　`cargo test --locked -p yezi-assets --lib`、`cargo test --locked -p yezi-catalog --lib`、`cargo test --locked -p yezi-core --lib -- installer_e2e_tests`，另测 304 和正式 IPC 拒绝值。
- **完成条件**　逐单通过实施验收。从真实 Release 输入观察首选、实际 HTTP 文件、摘要及最终动作。仅下载路径没有部署、提权或记账副作用。无变化 runner 不再写入虚假新版，有真实变化的正例仍成功。
- **交接内容**　16 的效果判定供 Windows、PKG 和 RPM 复用。17 的选包规则供 22、23、25、26、31 核对内容。18 并入三平台原生验收。改动影响已验收 deb 时复测 D2、D3 及受影响分支。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S06 · Linux AppImage、便携版与 RPM](../06-linux-formats/spec.md)。
