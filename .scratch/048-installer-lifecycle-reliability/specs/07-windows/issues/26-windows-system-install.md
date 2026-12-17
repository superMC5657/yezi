# Issue 26 · 按 Windows 产品身份和安装范围核对系统安装

Status: ready-for-agent
Blocked by: 16, 17, 24

[S07 · Windows 安装器与便携版](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

兼容性专项 · Windows 系统安装。直接前置为 [16](../../05-selection-results/issues/16-external-outcome.md)、[17](../../05-selection-results/issues/17-asset-compatibility.md)、[24](24-windows-pe.md)。直接后续为 [36](../../10-native/issues/36-windows-native.md)。原生验证见 [36](../../10-native/issues/36-windows-native.md)。

## 用户目标

在相同展示名、不同位数、每用户和全机安装并存时，定位实际被更新的实例。启动安装器、系统部署完成及实际产品可用要分别核实。

## 生产入口

- `crates/yezi-desktop/src/installer/{platform/windows,engine,paths,managed,uninstall}.rs`
- `crates/yezi-scanner/src/{registry,executable,display_icon}.rs`
- `crates/yezi-core/src/{installer_e2e_tests,services/installer_install}.rs`

## 共享核心的实施范围

1. 覆盖 MSI、NSIS、Inno Setup、未知 Setup EXE、MSIX 与 MSIXBundle。核对用户级与系统级记录、32/64 位注册表视图、产品或包身份、版本、入口和范围。支持合法大版本升级改变产品代码的情况，避免只凭展示名选择第一个结果。
2. 复用 16 的结果模型。处理委托子进程、异步写入、系统应用安装器复用进程或没有可等待句柄、需要重启和原安装仍在。按产品证据重新检查，等待期间不能重复启动，未确认变更不报新版成功。
3. 区分 UAC 用户取消、系统拒绝、用户关闭向导、引擎失败和外部变化。按实际安装器解释退出状态，保留 16 的重启处理及 24 的 PE 重分类。
4. 把实际作用域和可验证的官方卸载信息绑定到同一实例。MSIX 采用对应系统包身份，不能降级为同名 Win32 卸载器。用户更换安装范围或系统外部升级后，复核入口、旧凭据和更新缓存。

## 实施验收清单

- [ ] 在隔离注册表和包状态样例中构造同名两项及相同产品不同范围，验证用户级、全机版本的安装和更新计划。核实启动目标、实际版本与官方卸载预览只指向本次实例，另一项不变。
- [ ] 用受控进程和前后状态快照测试安装器先退出、子进程稍后写入、完全无变化、重启后生效、拒绝和取消。结合实际调用次数、注册表或包部署证据，断言不会重复打开安装向导。
- [ ] 核对 x86 兼容模式、x64、ARM64、MSIXBundle 设备选择、无版本资源和入口晚到的样例。真实部署和系统重启交给 36。
- [ ] 通过两壳正常入口和隔离执行器核对安装、启动、再次更新、重启盘点及官方卸载或系统处理结果。卸载未完成时保留记录，旧凭据不能移除另一范围的同名程序。

## 边界与交付

以平台已有官方机制处理安装和卸载，不自行编辑系统注册表来伪造部署结果。

先通过生产入口确认现状。已满足的行为补齐回归证据，确认缺口后再修改实现。用户可见变化经 `yezi-core` 接到两壳，记录测试替代点、成功与异常结果。将样例和复测步骤交给[原生验收](../../10-native/spec.md#format-tests)。

## Comments

- MSI 使用 Windows 系统目录中的 msiexec；UAC 在启动前返回取消与向导已经执行后返回 1602/1223 分开，后者保持待复核。NSIS/Inno 已知取消也不证明文件已回滚；1641/3010 传递重启状态。Linux 状态映射回归 `windows_exit_after_launch_is_not_a_prelaunch_uac_denial` 1/1，不代替原生注册表、包族、UAC 和 Installer 运行。
- 尚未验收 MSI 大版本产品码变更、完整 MSIX 身份与各注册表作用域；36 应在同名多实例环境复核安装后实际身份，不能凭展示名或进程退出作为证据。
- Windows 修订：同一个已校验下载在 OS 交接前及交接过程中保持路径与字节固定（父目录不能更名、文件不能改写或替换）。仅 CreateProcess 启动前返回 740 才通过系统 runas 请求用户授权，保留应用定义的参数；已返回的向导退出码不会触发第二次启动。当前 NSIS/Inno 保持原有交互式无参数策略。Linux 侧仅运行决策/参数与退出分类回归；Windows 真实授权、撤销和分离子进程待 native。

- MSIX、MSIXBundle 和对应 AppX 扩展保持仅下载，双壳标出由 Windows 应用安装程序手动处理。原路径只等待一次 ShellExecute 进程，不能核实当前用户注册、包族/完整包名、版本与 Bundle 选中的设备包；也没有绑定到实际包注册的应用激活或官方包卸载。不能降级成 Win32 EXE 交接，也不能以无进程句柄或返回码当部署成功。后续需接官方包注册枚举与包身份，并在 36 验证当前用户与全机/预配并存、x86/x64/ARM64、延迟注册、重新打开与官方卸载。当前不启动第三方部署；对已知 MSIX 历史记录也不会回退按同名 Win32 程序启动或卸载。
