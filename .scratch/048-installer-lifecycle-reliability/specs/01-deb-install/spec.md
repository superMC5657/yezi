# 048 / S01 · deb 选包、封存与系统授权

[048 执行入口](../../excutor.md) · [共同约束](../../excutor.md#contract) · [验证命令](../../excutor.md#test-commands)

从实际 Release 请求走到系统安装交接。普通用户选中兼容构建，旧包不会覆盖新版，缺少工具时仍有可用操作。

## 本规格负责的工单

[本地工单目录](issues/) · 编号沿用 048 全局编号，表内标出的其他规格只提供前置能力。

按表中顺序完成本阶段工单，跨规格前置按链接核实。遵守[现有控件的改动边界](../../excutor.md#ui)。

| 工单与逐项验收 | 直接前置工单 | 审查追踪与验收重点 |
|---|---|---|
| [01 · 打通隔离 deb 的生产调用链](issues/01-deb-integration.md) | 无 | 隔离测试 |
| [02 · 阻止新装、隐藏记录及授权期间的 deb 降级](issues/02-deb-no-downgrade.md) | [01](issues/01-deb-integration.md) | P1-01 · 隐藏或外部安装 3.0.0 后安装 1.0.0，系统仍是 3.0.0。 |
| [03 · 自动更新保留已安装的发行版和构建变体](issues/03-deb-variant.md) | [01](issues/01-deb-integration.md) | P1-02 · 同包同架构的 Ubuntu 构建不被 Debian 构建顶替。 |
| [04 · 验证封存交接、系统授权、长等待与并发释放](issues/04-deb-process.md) | [01](issues/01-deb-integration.md) | 系统授权与进程等待，配套 P2-09 |
| [05 · 由共享核心给两个壳提供安装能力和可用动作](issues/05-install-capability.md) | 无 | P2-06 · 双端提供相同可执行动作，缺助手不会连带禁用安装。 |

## 生产入口

`InstallerFacade::install_app_attempt` → `InstallEngine` → `download::select_download_asset_with_plan` → `deb::deploy` → `platform::linux`。对照 `installer_query`、两个壳的安装入口及 `installer_e2e_tests`。

## 实施顺序与边界

1. 以 01 建立独立工作目录、临时库和非特权包根。通过真实详情解析、HTTP、SHA-256、安装引擎与 dpkg 走通一条正例。保留实际版本、文件和数据库观测，声明替换了哪个系统交接点。
2. 02、03 分别解决版本与变体。显式安装、隐藏后的再次安装、更新都核对目标包。名称和架构一致时仍区分产品及发行版。原生比较、授权期间外部升级和安装后读回必须一致。
3. 04 验证父进程在 dpkg 完成前保持封存描述符，封存后复核摘要。测试继承 stderr、授权取消、代理缺失、维护脚本异常、排队和受限资源。长等待不能靠强杀 dpkg 解决。
4. 05 可独立进行。核心分别报告安装、更新、仅下载及卸载能力。缺少卸载助手不连带阻断可支持的安装，授权代理未知时允许正常系统授权尝试。

## 验收与交接

- **验证方式**　`cargo test --locked -p yezi-desktop --lib -- installer::deb installer::platform` 和 `cargo test --locked -p yezi-core --lib -- installer_e2e_tests`。
- **完成条件**　逐单通过实施验收。在隔离根内，正确的构建完成安装。3→1、授权期间 1→3 后尝试 2、错误架构和摘要不符均不能覆盖现有包。验证两个壳的可用动作、取消和失败结果，保留真实授权给 Issue 35。
- **交接内容**　交给 S02 可重放的隔离链、目标包身份及实际进程结果。向 S05 提供 03 的变体判断与 05 的能力结果。

将结果和未验证项写入相应工单的 `## Comments`。按 048 总计划执行时，记录后直接进入 [S02 · deb 入口、安装记账与失败恢复](../02-deb-recovery/spec.md)。
