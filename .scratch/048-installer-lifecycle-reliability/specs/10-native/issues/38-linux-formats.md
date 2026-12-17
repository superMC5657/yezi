# Issue 38 · 验证 AppImage、RPM、便携包和 Linux 双端任务链

Status: ready-for-human
Blocked by: 05, 14, 16, 18, 19, 20, 21, 22, 23, 34

[S10 · 分平台原生验收](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本工单核实候选产物，不承担其他工单的实现。直接前置为 [05](../../01-deb-install/issues/05-install-capability.md)、[14](../../04-downloads/issues/14-http-idle.md)、[16](../../05-selection-results/issues/16-external-outcome.md)、[18](../../05-selection-results/issues/18-download-only-formats.md)、[19](../../06-linux-formats/issues/19-appimage-ownership.md)、[20](../../06-linux-formats/issues/20-appimage-arch.md)、[21](../../06-linux-formats/issues/21-unix-permissions.md)、[22](../../06-linux-formats/issues/22-linux-portable.md)、[23](../../06-linux-formats/issues/23-rpm-lifecycle.md)、[34](../../09-feedback/issues/34-locale-accessibility.md)。

## 验收目的

验证 deb 之外的 Linux 格式、独立分发方式及环境差异，避免为修复 deb 损害其他正常用户。

## 生产入口

- `installer/{platform/linux.rs,engine.rs,tools.rs,portable.rs,terminal.rs}`
- `apps/tauri/src-tauri/src/commands.rs`
- `apps/gpui/src/stores/app_store/install/queue.rs`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 验收环境与操作

1. 在可丢弃的 Linux 桌面镜像中使用正式构建的两壳，分别覆盖有 dpkg、以 rpm 为主及无 helper 的环境。构造真正可运行且只记录自身版本和入口的 AppImage、RPM 与便携程序。
2. 核实启动、原位置替换、备份、恢复、存量应用管理与独立授权。对 RPM 使用隔离软件源和合成包，记录实际系统事务、授权窗口、执行范围与事后状态。

## 验收清单

- [ ] 在最终候选上逐项完成[双壳共用验收矩阵 C1–C6](../spec.md#common-tests)，分别记录 Tauri 与 GPUI 的实测结果。
- [ ] 已知合法 AppImage 真正启动并完成两次更新。错架构、旧授权、路径含 yezi-apps 的外部文件及包管理器接管测试保持原身份。
- [ ] RPM 的首次安装、升级、无变化、缺依赖、拒绝和取消分别核实实际系统包。普通 ZIP、Tar、单文件及终端接入在两种 umask 下验证。
- [ ] 切换发行版和工具可用性后双端动作一致。缺少 helper 时卸载限制明确，不影响支持的其他操作。
- [ ] 真实 Tauri WebView 与 GPUI 使用同一安装场景记录反馈和盘点结果，不能只依靠 AppStore 测试 recorder。
- [ ] 复测 17、18 的本机推荐、跨平台仅下载及不支持安装的压缩格式。用两壳记录实际请求文件和最终动作，确认仅下载不会启动安装器、解压或写入安装记录。
- [ ] 22 的独立 ELF、带私有共享库的归档、glibc、musl 和静态构建以实际启动核验。记录执行位、配置保护、原位恢复和独立授权。
- [ ] 23 在支持的 RPM 环境中从正式构建完成安装、启动、两次更新、外部变化盘点、预览、系统授权及单包卸载，再核对包数据库与管理记录。普通用户通过系统界面授权。验证保护包、反向依赖、附带删除、授权取消与拒绝、授权期间目标变化、中断恢复和卸载后写库失败。核实相邻包与管理记录。只有人工卸载指引不能通过。

## 边界与交付

与 35 分开验收。Debian 测试通过不能替代 RPM、AppImage 或外部用户路径测试。

仅在隔离的可丢弃目标环境执行。记录候选提交、产物、平台、真实系统交接与未验证项。任何密码只由用户在系统授权界面输入。完成后在下方追加证据。

## Comments

本轮 Debian 云环境不等于目标非 deb 桌面系统；没有真实的图形授权、RPM 事务、目标发行版重启及读屏器结果。Linux 便携包临时目录验证不替代本页各目标桌面的 C1–C6 和格式验证。
