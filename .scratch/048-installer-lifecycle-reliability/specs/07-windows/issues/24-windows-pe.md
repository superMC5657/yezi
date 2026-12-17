# Issue 24 · Windows 下载后重新核对安装器与便携布局

Status: resolved
Blocked by: none

[S07 · Windows 安装器与便携版](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-05**。没有直接前置。直接后续为 [25](25-windows-portable.md)、[26](26-windows-system-install.md)、[36](../../10-native/issues/36-windows-native.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)。

## 目标与复现输入

系统安装版只剩 Foo.exe。下载前为 setup_exe，嗅探后为无安装器签名的 CUI，仍进入 ExternalInstaller 通用执行分支。

## 生产入口

- `installer/{plan.rs:858,plan.rs:1035,plan.rs:1160,plan.rs:1346,engine.rs:1746,platform/windows.rs:290,pe_sniff.rs}`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 在内容嗅探后使用最终资产类型重验原安装布局。系统安装更新不能将明确的裸程序当作安装器执行。
2. 保留用户明确发起的正常便携安装以及已经绑定的单文件原位更新。自动更新不能静默改变作用域或旁路创建副本。
3. 让两端识别格式不兼容并返回可选资产或仅下载，不把不兼容视为取消。

## 实施验收清单

- [x] 通过本地 Release、下载和真实 PE 嗅探进入计划及执行。错误组合的子进程调用次数为零，旧程序和记录不变。
- [x] Windows GUI Setup、NSIS、Inno、MSI、MSIX 和正确布局的 CUI 各有正例。覆盖自动与显式选包。
- [x] 记录计划最终策略及文件效果，不能只断言嗅探枚举正确。

## 边界与交付

不因无法识别所有安装器而拒绝正常的交互安装向导。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

Linux 使用合成 PE 和模拟发行，在 CoreRuntime 的实际下载和规划入口跑通 system_update_rechecks_console_exe_after_download_before_starting：原系统安装分别经自动选包与明确选包，CUI 触发格式提示、runner 未调用、旧程序/SQLite 版本/便携目录未变。保留正常 GUI 或有安装器特征的向导路径。未把 Windows 原生包启动或 UAC 计作本机验收。

- [x] 分项核验：在本地 HTTP Release 与 SQLite 隔离环境中，自动与显式选择的 PE 布局冲突均在调用安装器之前拒绝。Windows 原生安装矩阵待验。

- PE 正、负样例还包括真实链接的 3 CPU GUI/CUI，ZIP/Bundle 伪装在解包前拦截；完整系统安装器 UI、UAC 及原生加载不记为 Debian 实测。

- [安装器样例源](../../../../../scripts/build-windows-installer-fixtures.py) 从本地链接程序生成实验室自有 NSIS 与 MSI。已在 Debian 13 验签快照的 NSIS 3.11、wixl 0.106 实际构建；静态识别 NSIS GUI 和 X64 MSI，msiinfo 核对 ProductCode、UpgradeCode 和 2.0.0。都未在 Linux 启动。另生成 .iss 留给 36 整体编译/运行；Linux 的 Inno 只是链接 PE 加嗅探标志。
- [同一实际下载与类型规划用例](../../../../../crates/yezi-core/src/installer_e2e_windows_handoff.rs) 把 GUI、NSIS、Inno 识别夹具、MSI 分别从本地 Release 带到自动与手选的精确字节及受控 Product 交接，固定 713b38b0 实测通过（真实 NSIS/MSI、Inno 嗅探夹具）。Windows 的真正 Inno 编译/交接、系统弹窗及安装/注销回执留 36。MSIX 源包与 bundle 的下载/资产选择、可信收据才能成功分别留在 26；Linux 类型/回执夹具不代替 Windows 原生签名和安装授权。

- Inno Setup 6.5.4 的官方原始资产（7,770,392 字节）独立对照 [JRSoftware 发行资产](https://github.com/jrsoftware/issrc/releases/expanded_assets/is-6_5_4) 和 [微软 WinGet 清单](https://github.com/microsoft/winget-pkgs/blob/master/manifests/j/JRSoftware/InnoSetup/6.5.4/JRSoftware.InnoSetup.installer.yaml)，SHA-256 均为 `fa73bf47a4da250d185d07561c2bfda387e5e20db77e4570004cf6a133cc10b1`。生产嗅探通过 PE 数据目录只读有界 RCDATA 区，按 [Inno 公开格式](https://github.com/jrsoftware/issrc/blob/is-6_5_4/Projects/Src/Shared.Struct.pas) 核对资源 ID、记录版本、大小、偏移和 CRC。用同一生产函数静态读取官方真实文件，文件与内存路径均识别 Inno，普通链接 GUI 两路径均不误分类；7 个嗅探单测通过，含非对应资源、截断和 CRC 不符。未执行或随补丁分发该文件。
- 复验实际 PE 下载、选择、交接决策：`python3 scripts/test-windows-setup-lifecycle.py --handoff-only --published-inno /临时目录/innosetup-6.5.4.exe --nsis /自有夹具/nsis.exe --msi /自有夹具/fixture.msi`。进程和注册表由隔离替代点观测；原生系统授权、真实执行和已装结果仍由 36 验收。

- 固定 `53c3c9a7` 在 Linux 以 `scripts/test-windows-setup-lifecycle.py --handoff-only --published-inno <已核实样本> --nsis <自建 NSIS> --msi <自建 MSI>` 实跑通过（23 秒）：厂商 Inno 6.5.4 原包未执行、未再分发；本地 Release 真实传输的字节与官方 SHA 保持一致，自动与手选都到达预期受控交接。普通 GUI、真实 NSIS/MSI 和没安装器标识的 CUI 对照覆盖；三 CPU 裸件和正确布局的私库 CUI 独立用例在 `713b38b0` 实跑。MSIX 的合法同产品下载、选择、当前用户系统交接替代与实际 SQLite 收据重开在 `fc58c84b` 的 `current_user_appx_release_requires_the_exact_registered_member_across_two_reopens` 通过。真实 Windows 系统执行、签名/UAC、注册、设备选择及重启另归 36，本单不是 36 的签字。
