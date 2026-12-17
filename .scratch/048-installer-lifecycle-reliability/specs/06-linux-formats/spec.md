# 048 / S06 · Linux AppImage、便携版与 RPM

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

保护外部文件的原归属，核实可执行架构和运行环境。补齐 RPM 从安装到授权移除的完整路径。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [19 · 外部 AppImage 更新不得获得卸载权限](issues/19-appimage-ownership.md) | 无 | P1-07 · 外部 AppImage 即使路径包含 yezi-apps 也没有移除权。 |
| [20 · 在替换 AppImage 前验证处理器架构](issues/20-appimage-arch.md) | 无 | P1-08 · 错误架构的 AppImage 不替换旧件，正确架构仍能更新。 |
| [21 · 区分自然 umask、已有共享目录和安全 PATH 接入](issues/21-unix-permissions.md) | 无 | P2-11 · 自然 umask 002 和 022 下安全路径可用，不静默更改已有目录权限。 |
| [22 · 验证 Linux 独立 ELF、便携目录和运行时兼容性](issues/22-linux-portable.md) | [17](../05-selection-results/issues/17-asset-compatibility.md)（S05）、[21](issues/21-unix-permissions.md) | Linux 便携版 |
| [23 · 补齐 RPM 安装、盘点、授权卸载与失败恢复](issues/23-rpm-lifecycle.md) | [11](../03-deb-inventory/issues/11-deb-inventory.md)（S03）、[16](../05-selection-results/issues/16-external-outcome.md)（S05）、[17](../05-selection-results/issues/17-asset-compatibility.md)（S05） | Linux RPM |

## 生产入口

`installer/{plan,tools,single_file,portable,terminal,managed,uninstall}.rs`、`platform/linux.rs`，以及现有系统包归属查询和恢复事务。

## 实施顺序与边界

1. 19、20 独立检查外部 AppImage 绑定与 ELF 架构。即使路径含 yezi-apps，外部实例也不能因更新取得移除权。移动旧件之前核对实际架构。
2. 21 用独立子进程分别验证 umask 002 和 022。给现有不安全命令目录提供可行替代，保留用户权限和配置。向 S08 交付 Unix 权限行为。
3. 22 用裸 ELF、带共享库的归档、静态程序、glibc 和 musl 构建验证实际部署。兼顾自管目录、绑定文件和系统包管理器已接管的路径。
4. 23 复用 11 的外部盘点与 16 的效果核实。按 RPM 原生包身份、版本和事务处理依赖、授权、卸载及恢复。系统导入先区分管理器，禁止用 deb 助手处理 RPM 或附带删除其他包。

## 验收与交接

- **验证方式**　`cargo test --locked -p yezi-desktop --lib -- installer::`。分别记录 002 和 022 的结果。RPM 高权限路径只在可丢弃系统验收。
- **完成条件**　逐单通过实施验收。外部 AppImage 两次升级后仍无移除权，错误架构不移动旧件。可用便携程序保持执行权限和私有依赖。支持的 RPM 环境具备正常单包卸载、取消、冲突和中断恢复用例。仅有手动卸载指引不满足 23。
- **交接内容**　将可运行样本、包状态和备份核对结果交给 S10 的 38。涉及共用包管理器逻辑时同时复测 deb。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S07 · Windows 安装器与便携版](../07-windows/spec.md)。
