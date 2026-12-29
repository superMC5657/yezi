# 048 / S07 · Windows 安装器与便携版

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

下载后根据真实 PE 类型选择执行策略，并在同名、不同位数和安装范围并存时只更新目标实例。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [24 · Windows 下载后重新核对安装器与便携布局](issues/24-windows-pe.md) | 无 | P2-05 · 系统版更新遇到裸 CUI 不执行该文件，合法便携版仍能使用。 |
| [25 · 验证 Windows 便携归档、独立 EXE 与目录升级恢复](issues/25-windows-portable.md) | [17](../05-selection-results/issues/17-asset-compatibility.md)（S05）、[24](issues/24-windows-pe.md) | Windows 便携版 |
| [26 · 按 Windows 产品身份和安装范围核对系统安装](issues/26-windows-system-install.md) | [16](../05-selection-results/issues/16-external-outcome.md)（S05）、[17](../05-selection-results/issues/17-asset-compatibility.md)（S05）、[24](issues/24-windows-pe.md) | Windows 系统安装 |

## 生产入口

`installer/{pe_sniff,plan,engine,portable,single_file,paths,uninstall}.rs`、`platform/windows.rs` 与 `yezi-scanner/src/registry.rs`。

## 实施顺序与边界

1. 24 从实际下载的 PE 内容重新核对系统安装与便携布局。系统版遇到裸 CUI 的子进程调用必须为零，合法裸 EXE 仍能走便携流程。
2. 25 对照单文件与含 DLL 的整目录归档，验证配置保留、快捷方式归属、占用失败、同卷备份和重启恢复。外部更新不增授移除权。
3. 26 使用 16 的结果契约，分别核实 MSI、Setup EXE、MSIX 与 MSIXBundle 的产品身份、安装范围、延迟部署和官方卸载后验。隔离验证各类结果，将真实 UAC、引擎取消和系统重启交给 36。

## Windows 私有测试目录

安装、升级和备份测试通过 [`private_tempdir()`](../../../../crates/yezi-net/src/test_support.rs) 在 `%LOCALAPPDATA%\yezi-tests\` 下为每次调用创建独立的 `.tmp*` 子目录。`LOCALAPPDATA` 必须是绝对路径。缺失、路径无效或创建失败时测试直接失败，禁止回退到用户主目录。

只有新建的空夹具目录设置独立的访问控制列表。所有者拥有完全控制权，子目录和文件继承该权限。父目录和既有文件的权限保持不变，安装器仍执行正式的备份隐私校验。

运行 `cargo test --locked -p yezi-net --lib private_tempdir_is_scoped_to_local_app_data` 核对父目录及正常释放后的清理。再用便携升级和备份恢复用例验证，即使本地应用数据目录向其他用户授予读取权，测试备份也能通过隐私校验。

## 验收与交接

- **验证方式**　覆盖 `installer::pe_sniff`、`installer::plan`、便携执行和核心安装 E2E。Windows 上编译两个壳并核对目标架构，Linux 的纯逻辑测试只用于前置回归。
- **完成条件**　逐单通过实施验收。验证选包后的实际文件、进程次数、安装记录及启动目标。3010 和 1641 均不得再次启动向导。无变化不报升级，通过前后状态样例核对待重启结果。同名另一安装范围内的产品与用户配置不变。
- **交接内容**　交给 S10 的 36 真实的 Windows 安装包、委托进程样例和用户范围矩阵。纯函数退出码模拟与真实重启证据单列。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S08 · macOS 应用包、PKG 与独立程序](../08-macos/spec.md)。
