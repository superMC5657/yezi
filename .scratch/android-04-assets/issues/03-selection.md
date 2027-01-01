# Android 04-03 · 展示适配依据并确认选择

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [04-02](02-ranking.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核候选选择、风险和确认。

## 交付

详情页展示文件名、架构、来源和不适配原因。变体由用户选择，刷新或换仓后重新验证所选标识。

## 验收

- [ ] 真机和模拟器验证设备差异、无候选、同级变体与设备信息失败。
- [x] 刷新换仓后旧选择不可继续。此步没有网络下载或安装动作。

## Comments

### 2027-01-01 · 交互与模拟器通过，真机受阻

基线 `cd90ddbc`，被测 `c997f6aa`。Windows x64、Rust 1.101.0、Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Tauri CLI 2.11.4、JDK 24.0.2、NDK r29、Build Tools 36.0.0、adb 37.0.0。[完整命令、实图和 SHA-256](../evidence/README.md)。

- `pnpm --dir apps/mobile check` 类型检查和 45 项通过，含 9 项选包用例。换仓、同名异凭据、设备与包名变化、旋转、目录事件后快照失败和迟到回执均覆盖。通过 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR .scratch/android-04-assets/evidence/browser --apk`。Playwright 1.56、Chromium 141 固定 IPC 实测，目视对照 Tauri [浅色](../evidence/browser/tauri-light.png)、[深色](../evidence/browser/tauri-dark.png) 和手机[推荐](../evidence/browser/mobile-recommended.png)、[横屏](../evidence/browser/mobile-landscape.png)、[大字号](../evidence/browser/mobile-unknown.png)。同凭据刷新保留手选，变更后失效。
- 在 apps/mobile 分别执行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 aarch64。两包 check_apk.py、apksigner 和 zipalign 均过。仅九个本地命令，无下载、安装或授权入口。
- Android 16 x86_64 Yezi03 飞行模式，隔离测试库和真实触控。[无候选](../evidence/emulator/none.png)、[同级变体](../evidence/emulator/variants.png)、[选择后横屏](../evidence/emulator/wide.png)、[同名换 ID 清除选择](../evidence/emulator/rebound.png)、[切换仓库](../evidence/emulator/newsource.png)通过。故意保留旧仓详情时命令拒绝，[页面不保留选择](../evidence/emulator/moved.png)。[强制刷新断网](../evidence/emulator/refresh.txt)保留正文、无候选。成功刷新使用回环 HTTP 与浏览器固定响应。两个独立 Kotlin 夹具验证[多 ABI](../evidence/emulator/ordered.png)和[设备信息失败](../evidence/emulator/empty.png)。
- `adb devices -l` 启动前和关闭后均无设备，运行期间只有 emulator-5578。缺 ARM64 真机，第一项保持未勾选。未跑真机或 API 24、真实外网、发布和安装候选。模拟器仅安装叶子隔离调试包。

### 2027-01-01 · 交互复验通过，真机仍受阻

基线 `cd90ddbc`，交付 `13372fc9`，修复 `d0f7ccd7`、`9c32389f`。Windows 10 x64，Rust 1.101.0，Node 24.14.0，pnpm 10.33.0，Vitest 3.2.7，Tauri CLI 2.11.4，OpenJDK 24.0.2，NDK r29，Build Tools 36.0.0，adb 37.0.0。[完整命令、调试包摘要和截图](../evidence/review/README.md)。

- `pnpm --dir apps/mobile check` 最终类型检查和 50 项通过。修前第一轮 3 项失败、第二轮 2 项失败。覆盖断网时回执成功或失败、两次零候选、过期收藏旋转后仅回读本地、换仓与旧结果。Playwright 1.56 / Chromium 141 执行 `python apps/mobile/tests/render.py $env:DEMO_OUT_DIR <输出目录> --apk` 和 03 流程均过。并发重建导致 03 首次重载超时，使用隔离构建副本重跑。目视对照 [Tauri 浅色](../evidence/review/browser/tauri-light.png)、[深色](../evidence/review/browser/tauri-dark.png)、[断网后同名换包](../evidence/review/browser/mobile-offline-replaced.png)和[大字号](../evidence/review/browser/mobile-unknown.png)，控件至少 44 CSS px。
- apps/mobile 执行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 aarch64，check_apk.py、apksigner、zipalign 均过。只保留九个本地命令。Android 16 x86_64 Yezi03 只读覆盖层中完成[离线收藏冷开](../evidence/review/emulator/reopen.png)、[同级手选](../evidence/review/emulator/picked.png)、[深色横屏](../evidence/review/emulator/landscape.png)、[同名改 ID](../evidence/review/emulator/rebound.png)、[换仓](../evidence/review/emulator/moved.png)、[无候选](../evidence/review/emulator/none.png)和[强刷失败](../evidence/review/emulator/refresh.txt)。两份 Kotlin 固定输入见 04-01。
- `adb devices -l` 运行时仅 emulator-5578，关闭前已移除转发，关闭后无设备。缺隔离 ARM64 真机，第一项不勾选。未跑 API 24、TalkBack 语音、外网或发布，未下载或安装候选、未申请权限。
