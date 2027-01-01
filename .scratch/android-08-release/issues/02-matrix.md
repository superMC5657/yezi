# Android 08-02 · 完成设备、隐私与桌面矩阵

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [08-01](01-candidate.md)

**后续回归**　[09A-03](../../android-09a-platform/issues/03-regression.md) 复核两种渠道的设备和隐私矩阵。

## 交付

按 08 矩阵测试同一候选文件，记录设备、API、文件摘要、性能结果及回归。核对实际包内资源、合并权限、日志和网络。

## 验收

- [ ] 真机覆盖完整安装升级链及取消、拒绝、进程回收。最低与目标系统版本有独立结果。
- [x] 对比 03 同设备基线，复跑 01 双壳检查。未验证平台或新失败明确列出。

## Comments

### 2027-01-01 · 模拟器与双桌面回归完成，真机受阻

起点 `474ae06e`，原样测试 APK `b439997f55b596758563636fde95dc982b2da6a5`，检查器 `4916265d`。Windows x64、adb 37、Emulator 36.4.9、OpenJDK 24.0.2、NDK r29、Rust 1.101.0、pnpm 10.33.0、Python 3.13。[矩阵与全部入口](../evidence/README.md)。同一份双 ABI #4005 的 SHA-256 为 `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242`。

- [API 24](../evidence/api24.md) 复现 Jackson 启动崩溃与关闭未知来源后会话待定，分别增加 API 判断和提交前授权检查。WebView 113 通过，原厂 52 可见更新提示但不能浏览。[API 36](../evidence/device/README.md) WebView 133 通过。`adb shell am start -W`、input、pm path、sha256sum、缓存与回收复核见各自记录。[受管回放](../evidence/managed/README.md)覆盖真实系统安装、检查、取消、重试、升级和卸载。回放使用独立身份，未对原样包提供临时证书或样本。
- `python -B apps/mobile/tests/test_check_apk.py` 7/7，四 APK 检查通过。[静态检查和宿主](../evidence/audit.md)、[日志](../evidence/device/logs.txt)及[请求](../evidence/managed/network.txt)。`pnpm --dir apps/mobile check` 修正用例过早点击后连续三次 132/132，`testUniversalDebugUnitTest` 两配置各 13/13，`render.py` 五组通过。
- [03 同机性能](../evidence/perf/README.md)重新运行 baseline.py。原包与双 ABI #4005 的首内容中位数 3070 / 2969 ms，卡顿 13.18% / 13.40%，P95 48 / 40 ms，PSS 110150 / 111323 KB。独立 Release 回放 5 次下载目录恒为 4132 KiB。[01 双桌面回归](../evidence/desktop.md) Windows 工作区 2921 通过、59 默认忽略、0 失败，另补 11 项。未跑 Linux、macOS、真机、线上链路或正式渠道。

### 2027-01-01 · 08 两轮复验，模拟器通过，真机仍受阻

`474ae06e` → 原交付 `df3d7424` → 产品 `3cfbed36`，检查器 `5c5b2179`。Windows x64、Rust 1.101.0、pnpm 10.33.0、JDK 24.0.2、Kotlin 2.3.10、Emulator 36.4.9、adb 37。[设备、隐私、性能、桌面、截图与命令](../evidence/review/README.md)。

- `adb -s emulator-5586` 与 `adb -s emulator-5578` 执行 install、input、pm path、exec-out cat 和 am kill。双 ABI #4007 SHA-256 `df55da81c021cbd2e39d430f4a770c312deb7790fc94fcd38d121d15a0530891`。API 24 WebView 113 和 API 36 WebView 133 的离线收藏、系统升级、回收重开均通过。原厂 WebView 52 只能提示更新。API 36 普通 shell 清缓存权限不足，隔离 AOSP 环境重试成功。03 与 #4007 同机首内容中位数 3036 / 2919 ms。
- `pnpm --dir apps/mobile check` 133/133，render.py 五组通过。授权从当前系统快照读取，补旧任务跨系统、拒绝及返回不自动提交测试。Gradle 两配置各 14/14，Core 和 mobile 宿主共 447 通过、5 默认忽略。原交付 Windows workspace 2921 通过、59 忽略、另补 11。含布局修改的 pnpm check 复跑 2592/2592，保留夹具和弹窗失败记录。
- [受管应用](../evidence/managed/README.md)和[重复下载](../evidence/perf/README.md)复核既有隔离回放，未用 #4007 执行线上安装。无专用 ARM64 真机，未跑系统 OTA、API 25 设备、真实低内存、Linux 或 macOS。真机项保持未勾选。
