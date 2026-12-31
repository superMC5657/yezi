# Android 07-02 · 手动检查发布版本

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-01](01-inventory.md)

## 交付

按关联项目和有效发布仓发起检查，复用更新规则与缓存。把发现新 Release 与包版本已确认可升级分开。

## 验收

- [x] 部分失败保留其余项目。迟到批次、换仓、无候选均不能覆盖更可信的结果。
- [x] 检查本身不下载 APK。桌面更新检查和规则测试继续通过。

## Comments

### 2027-01-01 · 手动更新检查通过

固定基线 `1ef3c0d192b0aaefb3823ae91d62c01a0d0df871`。被测实现 `0a4b7c917e2b3181ff64707bb79b42d5c9f82e47`。Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Python 3.13.0、adb 37，Android 16 API 36 x86_64。[入口和复验](../evidence/README.md)。

- `cargo test --locked --offline -p yezi-core --lib -- apk_download::updates:: updates_check:: updates_rules::` 共 39 通过。Android 8 项覆盖部分失败、无候选、迟到批次与包查询、换仓、规则变化、同标签不同 Release ID、ETag 304 与重启。桌面更新检查 25、规则 6。工作区 2,911 通过、0 失败、59 默认忽略，来源分仓、两端事件恢复和独立 HTTPS 补跑见[日志](../evidence/host.txt)。
- `pnpm --dir apps/mobile check` 123 通过，`pnpm --dir apps/tauri check` 2,591 通过、1 跳过。浏览器 `render.py --updates` 的[移动视口和桌面实渲染](../evidence/browser/README.md)通过。桌面默认双壳构建、工作区 Clippy 与格式检查通过。
- 模拟器通过 adb reverse 仅接本机固定 HTTPS，触控「检查更新」。[检查时段](../evidence/emulator/upgrade.txt)仅 GET releases/latest 一次，下载记录仍 1 条。[发现新版本，待核对](../evidence/emulator/07-found.png)显示 #25 → v2.6.0，打开详情并主动确认下载后才请求二进制。[请求日志](../evidence/emulator/network.txt)。
- 无真实账号和获准真机，未跑线上请求或真机。换仓与多项目部分失败用核心回环和浏览器固定响应验证。06 回执无 Release ID 时按已知标签比较。
