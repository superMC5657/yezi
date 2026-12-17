# Issue 12 · 让导入的 Orca IDE 与 GNOME Orca 保持独立

Status: resolved
Blocked by: 11

[S03 · deb 版本、外部盘点与 Orca 身份](../spec.md) · [048 执行入口](../../../excutor.md) · [验证命令](../../../excutor.md#test-commands)

本轮审查主责 **P2-03**。直接前置为 [11](11-deb-inventory.md)。直接后续为 [35](../../10-native/issues/35-deb-release-acceptance.md)。原生验证见 [35](../../10-native/issues/35-deb-release-acceptance.md)。

## 目标与复现输入

stablyai/orca 通过 system_import 纳管后失去原入口，按仓库名修复可能命中 /usr/bin/orca。既有审查只确认误绑定风险，未证明误卸载。

## 生产入口

- `crates/yezi-core/src/services/scanner.rs:226`
- `crates/yezi-scanner/src/{matcher.rs,executable.rs:597,linux.rs}`
- `installer/{managed.rs:690,deb.rs:240}`
- `assets/data/catalog.json:10105`

上文 `installer/` 指 `crates/yezi-desktop/src/installer/`。行号按 `74d569ed` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 导入与维护旧记录时保留可核实的包身份和入口关系，使用与 11 一致的协调逻辑。显示名、规范应用标识与包名分别承担各自职责，不做按仓库硬编码例外。
2. 把 GUI 主程序、/usr/bin/orca-ide 的 CLI 包装、GNOME /usr/bin/orca 和 NoDisplay 项放在同一组样例中。导入时核对实际用户选择的对象。
3. 检查在线精选收录库与离线种子输入是否一致。若外部清单确需修改，另记录源仓库待办，不凭客户端覆盖外部源。

## 实施验收清单

- [x] 隔离 PATH 与包数据库，同时安装两个合成包。通过双端实际导入参数进入 Core，移走 IDE 后执行盘点、启动、尝试更新和卸载预览。对 GNOME 入口的启动、安装和移除调用均为零。
- [x] 恢复 IDE 后只能重新关联正确包，正常升级和移除不影响 GNOME。再测只有 GNOME、仅有 CLI、旧版无凭据和同名不同包。
- [x] 增加另一组仓库名、应用名、包名、可执行文件名各不相同的正常样本，避免将规则做成 Orca 特例。

## 边界与交付

旧 system_import 证据不足时给出再次核对入口。保留可独立验证的正常导入。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments

- `imported_ide_never_rebinds_to_another_package_with_the_repo_name` 通过共享的 ScannerFacade→Core 生产导入。真实隔离 dpkg 同装 Orca Screen Reader 与 Orca IDE；拒绝将前者作为 IDE 导入。移除 IDE 后刷新隐藏，启动、更新和卸载预览均未对另一个包执行系统动作；恢复仅重新关联 native-editor。另以 other/canvas、Paper Cut、studio-pack、sketch-app 四个不同名字验证正常导入。
- 精选源 superMC5657/yezi-catalog 的 catalog.json（blob 376c845537f8b08540cca94f4689a9c577b234a9）给 stablyai/orca 的 Linux 标识包含 orca-ide、orca；本地种子仅 orca-ide。源库待办：维护者核实并去掉会与屏幕阅读器混淆的通用别名。未修改或覆盖在线清单。
- 尚未验证两套原生 UI、仅 CLI 与 NoDisplay 的全部实机组合，不据此宣布原生验收通过。

- 使用仓库内真实 stablyai/orca 精选种子，两个实际私有 dpkg 包并存，同一 IDE 含 GUI、专用 CLI 包装与隐藏桌面项，读屏器具有相同显示名。实际 Core 导入所选 CLI、启动只命中该包装；旧无凭据错误路径禁止启动及移除。重新导入真实 GUI 后通过实际 Release HTTP 与已密封包升级、预览并确认卸载，只改变 IDE 包，GNOME 路径仍在且从未启动。仅剩读屏器的导入被拒，装回仅 CLI 的实际包可导入。两端各自的导入参数独立验收见集成阶段。


- Tauri 原导入弹窗已验证两个合法选项的确切 wire 参数：同一 stablyai/orca 和 atelier-editor:all，可分别明确选 GUI 与 CLI，不提交来自扫描器的卸载命令或 GNOME 入口。两个壳、Core 共用此 JSON 用例；GPUI 选择和扩展后 Core 私有 dpkg 操作日志等待同一固定候选复验。原生 35 不等同于这里的导入参数契约。

独立验收：两个界面真实选择回调生成相同的既有 RPC 数据，不包含卸载命令；同一 wire 样例通过实际 Core 与私有 dpkg/SQLite。两包并存、IDE 消失/恢复/更新/移除、只剩读屏器、CLI/隐藏项、无凭据旧记录均有实际覆盖，包括 curated_gui_cli_hidden_launcher_and_legacy_reader_remain_separate。不代表发行版原生交互已验。
