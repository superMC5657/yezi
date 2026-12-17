# Issue 02 · 阻止新装、隐藏记录及授权期间的 deb 降级

Status: resolved
Blocked by: 01

[S01 · deb 选包、封存与系统授权](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P1-01**。直接前置为 [01](01-deb-integration.md)。直接后续为 [07](../../02-deb-recovery/issues/07-deb-install-recovery.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

已装 3.0.0，移走入口后盘点隐藏，以 Install 安装同包 1.0.0。审查已在隔离根观察到降级。

## 生产入口

- `installer/{engine.rs:325,deb/install.rs:117,platform/linux.rs:8}`
- `crates/yezi-db/src/apps.rs:84`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 以封存归档中的 Package、Architecture、Version 为准，查询同一系统根的实际状态，明确区分未安装、部分安装、已安装、查询出错。隐藏管理记录只提供核对线索。
2. 在新装、显式选包、重装及更新中都按 dpkg 原生顺序比较。精确处理 all、native、foreign 和已确认的迁移。相同版本允许显式重装或修复。
3. 最终 dpkg 参数核对目标平台支持的 --refuse-downgrade 或 -G，使用拒绝降级保护，检查实际状态，处理跳过但返回成功的情形。授权期间不持有数据库写事务。

## 实施验收清单

- [x] 复现 3→1、外部 3→1 及隐藏后 3→1，目标保持 3，预先可知时授权次数为零。
- [x] 在可暂停 runner 授权窗口中把 1 外部更新到 3，继续安装 2，实际包仍为 3，也不将 2 写入数据库。
- [x] 覆盖 epoch、revision、预发布、同版重装、允许的升级、同名异架构和查询失败，确认不给其他架构或旧实例授予权限。

## 边界与交付

选包前的预判和 dpkg 的最终结果要分别验证。普通同版本更新提示由 10 负责。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

- 所有 deb 部署在授权前读取同一根的 dpkg 状态、独立于管理记录，原生 `dpkg --compare-versions` 比较完整版本。最终安装启用 `--refuse-downgrade`，并复核实际包身份；可见旧入口仍另行验证。
- `external_install_and_change_during_consent_never_downgrade` 在隔离 dpkg 实际通过：1:3.0-1 对 RC 版本在 runner 之前拒绝；独立更新到 1:4.0-1 后，较旧 1:3.0-2 被 dpkg 跳过、不写管理记录。已有隔离安装/重装/异架构/部分安装和修复场景继续通过。真实系统授权仍留给 35。

- 隔离 Debian 套件 25/25。显式隐藏已装 3.0-1 并尝试 1.0-9，系统版本和原记录不动；隔离 dpkg 数据库临时不可读同样未调用授权 runner。原竞态、epoch/revision/RC、同版、异架构等真实隔离回归一起通过。
