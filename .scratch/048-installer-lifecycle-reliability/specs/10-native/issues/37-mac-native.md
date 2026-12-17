# Issue 37 · 原生 macOS 双壳安装和恢复验收

Status: ready-for-human
Blocked by: 05, 14, 18, 28, 29, 30, 31, 34

[S10 · 分平台原生验收](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本工单核实候选产物，不承担其他工单的实现。直接前置为 [05](../../01-deb-install/issues/05-install-capability.md)、[14](../../04-downloads/issues/14-http-idle.md)、[18](../../05-selection-results/issues/18-download-only-formats.md)、[28](../../08-macos/issues/28-mac-product.md)、[29](../../08-macos/issues/29-mac-framework-links.md)、[30](../../08-macos/issues/30-mac-pkg.md)、[31](../../08-macos/issues/31-mac-portable.md)、[34](../../09-feedback/issues/34-locale-accessibility.md)。

## 验收目的

在系统包、外部应用和归档路径上核实应用可启动、签名、权限、原位替换与恢复。

## 生产入口

- `installer/{platform/macos.rs,bundle.rs,portable.rs,engine.rs}`
- `crates/yezi-scanner/src/macos.rs`
- `.github/workflows/ci.yml`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 验收环境与操作

1. 在隔离 macOS 环境运行两个壳，准备包含真实 Framework、合法测试签名、XML 与二进制 plist 的最小应用以及独立 PKG。
2. 通过正常扫描导入，真实调用系统挂载、打开及安装流程。检查原包、备份、实际启动的身份和版本，避免只看文件存在。

## 验收清单

- [ ] 在最终候选上逐项完成[双壳共用验收矩阵 C1–C6](../spec.md#common-tests)，分别记录 Tauri 与 GPUI 的实测结果。
- [ ] 覆盖 DMG 挂载与释放、应用包 ZIP 和 tar、PKG、普通便携包、标准和用户目录、无写权限、用户改名及二次更新。
- [ ] 同名不同 ID 被拦截，合法应用可完成首次绑定和两次更新。记录签名校验、Framework 加载及实际启动。
- [ ] 发布失败保留或恢复旧包，旧记录和相邻应用一致。未授权外部应用无法移除。用真实 Installer.app 覆盖系统和用户 Applications、CLI、外部旧版升级及延迟出现。PKG 取消和无变化退出不伪造版本。
- [ ] 真实 IPC、GPUI 事件和系统交互证据分别记录，未验证架构和权限条件单列。
- [ ] 复测 17、18 的本机推荐、跨平台仅下载及不支持安装的压缩格式。用两壳记录实际请求文件和最终动作，确认仅下载不会启动安装器、解压或写入安装记录。
- [ ] 31 的独立 Mach-O、Universal、带私有 dylib 的普通便携归档在相应环境完成实际启动、两次原位更新、权限失败恢复和受控移除。核实从原目录加载的私有库、运行版本、签名和系统隔离提示。分别记录 Intel、Apple Silicon 及可用转译环境，不由模拟结果推断本机可执行。

## 边界与交付

与 36、38 可在各自依赖完成后独立验收。

仅在隔离的可丢弃目标环境执行。记录候选提交、产物、平台、真实系统交接与未验证项。任何密码只由用户在系统授权界面输入。完成后在下方追加证据。

## Comments

本轮 Debian 开发环境没有可丢弃 macOS 主机。plist、受控框架或本地文件树的验证不等于 macOS 安装授权、Gatekeeper、安全恢复、重启与原生辅助技术；本页所有原生项保持未勾选。
