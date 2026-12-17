# Issue 12 · 让导入的 Orca IDE 与 GNOME Orca 保持独立

Status: ready-for-agent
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

- [ ] 隔离 PATH 与包数据库，同时安装两个合成包。通过双端实际导入参数进入 Core，移走 IDE 后执行盘点、启动、尝试更新和卸载预览。对 GNOME 入口的启动、安装和移除调用均为零。
- [ ] 恢复 IDE 后只能重新关联正确包，正常升级和移除不影响 GNOME。再测只有 GNOME、仅有 CLI、旧版无凭据和同名不同包。
- [ ] 增加另一组仓库名、应用名、包名、可执行文件名各不相同的正常样本，避免将规则做成 Orca 特例。

## 边界与交付

旧 system_import 证据不足时给出再次核对入口。保留可独立验证的正常导入。

以生产入口复现，保留真实成功及失败的回归测试。用户可见行为先在共享核心定义，再分别验收 Tauri 和 GPUI，包含延迟或失败回执。只涉及渲染时保持核心契约不变。完成后在下方追加证据。

## Comments
