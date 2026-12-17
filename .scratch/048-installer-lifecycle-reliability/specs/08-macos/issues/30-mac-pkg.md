# Issue 30 · 使用 macOS 原生安装证据核对 PKG 结果

Status: resolved
Blocked by: 16, 27

[S08 · macOS 应用包、PKG 与独立程序](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-04**。直接前置为 [16](../../05-selection-results/issues/16-external-outcome.md)、[27](27-mac-import.md)。直接后续为 [37](../../10-native/issues/37-mac-native.md)。原生验证见 [37](../../10-native/issues/37-mac-native.md)。

## 目标与复现输入

PKG 经 open -W 完成后，通用发现可能找不到 /Applications 下刚安装的应用，也可能沿用不变的旧路径。

## 生产入口

- `installer/{platform/macos.rs:467,engine.rs:1498,engine.rs:911}`
- `crates/yezi-scanner/src/{macos.rs,executable.rs:592}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 安装前后读取适用的系统包凭据、标准 Applications 目录、已知用户目录和 Bundle 身份，使用 16 的结果契约处理延迟完成。
2. 区分启动失败、可证实取消、拒绝授权、安装成功、已安装但无图形入口和待确认。只凭 open 退出或同名旧程序无法确定结果时提供重新检查。
3. 更新时复用可核实的现有应用，保留 PKG 的系统管理归属，禁止把包管理安装误转成可由 YeZi 移除的自管 Bundle。

## 实施验收清单

- [x] 用隔离目录与包凭据样例覆盖首次安装到 /Applications、用户 Applications、仅 CLI 以及外部旧版升级都有可观测结果，验证安装后重启盘点。
- [x] 无变化退出、取消、另一个同名应用、延迟出现和安装失败均不得写入虚假新版。
- [x] 两端显示同一结果及可用动作。记录系统交接替代点，将真实 Installer.app 交互交给 37。

## 边界与交付

真实系统安装必须在一次性 macOS 环境中验收，见 37。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
- /usr/bin/open -W 退出仅表示向导已结束，非零退出保留待核实。增加系统 / 用户 Applications 的文件系统探测：核对实际 Bundle ID、Info.plist 声明的主程序、pkgutil 文件所有者和对应包回执，拒绝同名异身份、缺回执及多所有者。真实临时目录中两种安装位置、同名既有 app 和无回执均已测。Apple Installer.app/原生 pkgutil 未在 Linux 运行；此部分不代表全程已通过。

- S16 适配：单组件 flat PKG 的 PackageInfo 提供目标 ID/版本；不展开它的有效载荷或脚本。候选来自 pkgutil 实际归档文件清单和 install location，接受 Bundle 声明的真主程序或标准 CLI 入口，核对文件拥有者与唯一有效包回执；写入/恢复 S16 的同一份持久化证据。另测临时双 Applications 目录、初始无回执、所有者不匹配、复数所有者、包元数据截断。多组件 Distribution 包尚无此身份正路；无结果不记为成功。真实 pkgutil/Installer.app 仍未运行。

### 原始验收逐项对照

1. 部分验证：隔离系统/用户 Applications、真实 flat PKG/XAR 元数据、CLI 路径筛选与 SQLite 共用回执；原生 pkgutil 读包及不同位置真实安装、重启未跑。
2. 部分验证：无回执、非唯一归属及同名非目标拒绝；单组件 flat PKG、可从嵌入组件静态一致确认身份/版本的 Distribution 有通路；多组件或身份不明不会据此冒报成功。迟到注册已通过真实 SQLite 多次关闭再打开验证：不匹配的当前文件所有者保持待核实，唯一正确的包回执才按实装本地版本登记，不授予删除许可。真实 Installer.app 取消、失败及系统 pkgutil 仍需 37。
3. 分层验证：通过共享 Core 输出状态；新增的两壳回归以实际安装动作和接收事件边界覆盖 GUI / CLI 的同一结果，Tauri 的实际 hook 套件 81/81（含两种 PKG），GPUI 在固定 ef137f52 的 `pkg_gui_and_cli_use_the_same_pending_and_late_confirmed_receipts` 1/1。系统交接替代点只是子进程返回、实际本地文件树与收据查询；未启动 Installer.app。

- XAR 元数据也识别标准 Distribution 内唯一、嵌入且身份/版本一致的组件；不执行 Distribution 脚本，不从网络获取引用。不把多个可选组件或身份有歧义的 PKG 当作已确认。

- 374bcb02 的 [CLI 原生清单适配回归](../../../../../crates/yezi-desktop/src/installer/platform/macos/pkg.rs#L395) 实测：临时根下仅有 CLI 时完成首次已证安装，重启后相同版本未记成功，其他软件包拥有者即使报告目标版本也未记成功；正确包回执补齐后重启得到实际版本，保留系统包归属且无移除许可。[GUI 延迟与错误所有者隔离回归](../../../../../crates/yezi-desktop/src/installer/platform/macos/pkg.rs#L292) 独立覆盖 GUI 迟到出现及错误所有者。这里是同一真实回执解析/SQLite 核对上的文件和原生文本替代，并非运行 pkgutil 或 Installer.app；真实向导取消、授权和双壳原生命令继续由 37 验证。

### 分项证据与目标机复测（不改变上方原始验收项）

- [x] Tauri 实际安装 hook、GPUI 实际队列和事件消费对 GUI/CLI 给出同样结果：取消、失败、待核对及同一次迟到已提交；重新读清单时拒绝未提交或其他代的回执。
- [ ] 通过 37 核验 Installer.app／pkgutil 及原生交互后，两端实际显示和可用操作。

- 固定 b8e0f9ce 的 Desktop 公开生命周期适配（reopened_delayed_pkg_install_checks_the_current_owner_before_registering、cli_pkg_recheck_requires_changed_exact_receipt_and_preserves_system_ownership、pkg_open_only_reports_handoff_and_an_unambiguous_spawn_failure）全过：分别在隔离系统与用户 Applications 加上 CLI 用真实文件/SQLite 关闭再打开；错所有者、相同展示名、未改旧版本、交接失败或交接后等待都不会登记假新版，正确的迟到凭据才完成。Tauri 实际 hook 的同场景证据和 GPUI 真实队列在前记录。仅替代 Installer.app 命令结果与 pkgutil 的本机回执；关闭向导/非零不独立构成用户取消证据。原生签名、真实系统交互和权限归 37。
