# Android 07-02 · 手动检查发布版本

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [07-01](01-inventory.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核当前版本与候选版本对照。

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

### 2027-01-01 · 07-02 两轮复验通过，保留逆序脚本差异

基线 `1ef3c0d1`，交付 `ccb00915`，修复 `dda4e0bf`、`920eea82`。最终测试对象 `920eea82344fbd2b12f377c72dae4f4113c98a05`。Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Chromium 141、adb 37、API 36 x86_64。[复验总表](../evidence/review/README.md)。

- `cargo test --locked --offline -p yezi-core --lib -- apk_download::updates:: updates_check:: updates_rules::` 41 通过，覆盖限流、部分失败、规则与映射离线重算、换仓、无候选、ETag 和迟到检查。移动桥另测先进入的设备查询延迟返回。Tauri 与 GPUI 默认构建、跨仓夹具、事件恢复通过。[宿主节选](../evidence/review/host.txt)。
- `pnpm --dir apps/mobile check` 128 通过，`pnpm --dir apps/tauri check` 加载跨仓夹具后 2,592 通过。`python -B apps/mobile/tests/render.py <demo> <输出> --updates` 及前序四组通过。[深浅色、横屏与限流对照](../evidence/review/browser/README.md)。
- 模拟器 `adb -s emulator-5578 shell input` 实点[检查](../evidence/review/emulator/07-found.png)仅请求 releases/latest，下载仍 1 条。[离线重启](../evidence/review/emulator/07-offline.png)及缓存详情零 GET，[503](../evidence/review/emulator/07-failed.png)保留 v2.6.0 并显示未确认 1。旧 HTTP 被取消，脚本要求旧 IPC 后完成的断言失败。两次 IPC 及迟到后复读均为 v2.6.0，未新增下载。[实际顺序与日志](../evidence/review/emulator/upgrade.txt)。未连接真实账号和外网。物理真机不可用。
