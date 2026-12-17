# Issue 36 · 原生 Windows 双壳安装和结果验收

Status: ready-for-human
Blocked by: 05, 14, 16, 18, 24, 25, 26, 34

[S10 · 分平台原生验收](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本工单核实候选产物，不承担其他工单的实现。直接前置为 [05](../../01-deb-install/issues/05-install-capability.md)、[14](../../04-downloads/issues/14-http-idle.md)、[16](../../05-selection-results/issues/16-external-outcome.md)、[18](../../05-selection-results/issues/18-download-only-formats.md)、[24](../../07-windows/issues/24-windows-pe.md)、[25](../../07-windows/issues/25-windows-portable.md)、[26](../../07-windows/issues/26-windows-system-install.md)、[34](../../09-feedback/issues/34-locale-accessibility.md)。

## 验收目的

验证实际条件编译、ShellExecute、UAC、注册表和重启行为。Linux 纯函数测试无法单独证明这些结果。

## 生产入口

- `installer/{platform/windows.rs,pe_sniff.rs,plan.rs,engine.rs}`
- `crates/yezi-core/src/installer_e2e_tests.rs`
- `.github/workflows/ci.yml`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 验收环境与操作

1. 在可丢弃 Windows 镜像分别构建和运行两个壳。准备可观察产品标识、版本、文件及退出状态的测试安装包。
2. 分别记录真实安装、可控返回码进程及纯函数三类证据。用系统界面完成人工授权。遇到需要重启的返回值时保留快照，验证重启后真实状态。

## 验收清单

- [ ] 在最终候选上逐项完成[双壳共用验收矩阵 C1–C6](../spec.md#common-tests)，分别记录 Tauri 与 GPUI 的实测结果。
- [ ] MSI 0、3010、1641、1602 和允许的向导降级分支分别断言调用次数、最终产品版本和任务结果。重启测试明确区分模拟退出码与真实重启。
- [ ] NSIS 1/2、Inno 2/5、未知引擎 1/2、740 和 1223 按事件来源核对。启动失败不重复打开，普通错误不被误当作取消。
- [ ] MSIX、MSIXBundle、独立 EXE、ZIP、系统版遇到裸 CUI 和安装器委托进程有正常与异常案例。无变化退出不能虚报升级。
- [ ] Tauri 经过真实 WebView IPC，GPUI 经过实际 AppStore 与 Core。对比重启盘点、旧记录、官方卸载入口和原位文件。
- [ ] 复测 17、18 的本机推荐、跨平台仅下载及不支持安装的压缩格式。用两壳记录实际请求文件和最终动作，确认仅下载不会启动安装器、解压或写入安装记录。
- [ ] 25 的裸 EXE、ZIP 与各类 Tar 样本至少覆盖一款实际需要 DLL 的应用，核实启动版本和实际加载的测试依赖。验证用户改名、升级时被占用、清单升级、失败恢复和卸载后用户配置及快捷方式。
- [ ] 26 的每用户与全机安装并存，分别核实 32/64 位注册表、目标包身份、升级范围和实际卸载结果。分别记录 x86 兼容运行、x64、ARM64 和 MSIXBundle 实际部署结果。覆盖委托进程、无版本资源、入口晚到、重启后生效与仍无变化。不能替同名的另一实例变更记录。

## 边界与交付

原生验收与实现分开记录。缺少真实环境时保留待验证项。

仅在隔离的可丢弃目标环境执行。记录候选提交、产物、平台、真实系统交接与未验证项。任何密码只由用户在系统授权界面输入。完成后在下方追加证据。

## Comments

本轮只有 Debian/Linux 开发环境，签名 Windows 安装器、Windows 桌面与实际 UAC 交互、重启及屏幕阅读器均未实测。可移植解析器/伪系统回执的通过不能代替本单。需在可丢弃 Windows 虚拟机以两个实际壳逐项走本页清单。
