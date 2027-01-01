# Android 06-01 · 确认安装目标和来源授权

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-04](../../android-05-download/issues/04-progress.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核来源授权与目标确认。

## 交付

展示应用、包名、版本、来源及摘要结论。仅在具备安装能力的构建中声明 `REQUEST_INSTALL_PACKAGES`，在用户主动安装时才检查来源授权，提供可退出的系统设置流程。对照 02 的浏览构建核对合并后的 Manifest。

## 验收

- [x] 缺少官方摘要时要求额外确认。包名冲突或文件变化时阻断。
- [x] 拒绝授权、设置返回、旋转和重复点击均不自动提交或反复弹窗。

## Comments

### 2027-01-01 · 确认与授权通过

固定基线 `7ac3a03e`，被测 `21c12e4b55a173804b1915d02381b367c8308b7c`。Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7、Chromium 141、Tauri CLI 2.11.4、JDK 24.0.2、SDK 36、Android 16 x86_64 模拟器。[工具链、隔离与命令](../evidence/README.md)。

- `pnpm --dir apps/mobile check` 类型检查和 94 项通过，安装 18 项。按[浏览器记录](../evidence/browser/README.md)执行 `render.py --installs`，目视对照 Tauri 深浅主题、横屏和 140% 字号。浏览器仅固定 IPC。
- `pnpm exec tauri android build --debug --apk --target x86_64` 两种构建和 aarch64 安装版通过。对比 02 同散列 APK 的 `aapt2 dump permissions`，`python tests/check_apk.py <apk> x86_64 --browse` 验证无请求安装权限或安装回调。安装版只增请求权限、私有接收器与 43 个种子包名。[最终 Manifest 与散列](../evidence/build.txt)。曾因共享缓存混入回放内容，废弃两份对照包，强制重编并检查原生库通过。
- 真实 WebView [缺摘要勾选](../evidence/emulator/final-risk.png)、[拒绝](../evidence/emulator/final-reject.png)、[授权返回](../evidence/emulator/final-returned.png)、[旋转](../evidence/emulator/final-landscape.png)均未自动提交。未勾选的 IPC 被拒，双击后只有一行。[回执](../evidence/emulator/consent.txt)。[同长度换包](../evidence/emulator/changed.png)被清理，[签名冲突](../evidence/emulator/conflict-confirmed.png)未覆盖原包，错包名由核心和固定 HTTPS 验证。未跑 API 24–25、TalkBack 语音或 ARM64 真机，当前无对应隔离设备。

### 2027-01-01 · 两轮复验 · 通过，限受控环境

基线 `7ac3a03e`，交付 `792a2d86`，修复 `a12d7236`、`ef23c43e`。最终测试对象 `ef23c43e6a06a920ac29239ffb53943d1f11b27b`。[工具链、失败记录与命令](../evidence/review/README.md) · [宿主回执](../evidence/review/host.txt) · [设备步骤与日志](../evidence/review/emulator/README.md)。

- Node 24.14.0、pnpm 10.33.0、Vitest 3.2.7。`pnpm --dir apps/mobile check` 类型检查与 103 项通过，含安装 27 项。首轮修前 5 项失败，第二轮 3 项失败。覆盖后台设置超时、离开页面、迟到拒绝、任务替换、文件变化时重读失败、跨页保留名称和精确长版本码。
- Chromium 141 固定 IPC。`python -B apps/mobile/tests/render.py <桌面 Demo> <输出> --installs` 及 03–05 三组通过。目视对照 [Tauri](../evidence/review/browser/tauri-light.png)、[确认页](../evidence/review/browser/mobile-confirm.png)、[横屏](../evidence/review/browser/mobile-landscape.png)、[大字号](../evidence/review/browser/mobile-large.png)与[关窗后反馈](../evidence/review/browser/mobile-late.png)。
- Android SDK 36、Tauri CLI 2.11.4。`pnpm exec tauri android build --debug --apk --target x86_64` 生成两版，`python tests/check_apk.py <apk> x86_64 --browse` 和 `aapt2 dump permissions` 证实浏览版权限与 02 相同。初次两份对照包混入回放依赖，已废弃并隔离重建。[最终 Manifest、签名和散列](../evidence/review/build.txt)。
- Android 16 x86_64，adb 37。模拟器断开回环后，[未校验](../evidence/review/emulator/final-risk.png)、拒绝、[设置返回](../evidence/review/emulator/final-returned.png)与旋转均无自动提交。同长度换包[被阻断](../evidence/review/emulator/changed.png)。API 24–25 设备、TalkBack 语音及 ARM64 真机未跑，无对应隔离环境。
