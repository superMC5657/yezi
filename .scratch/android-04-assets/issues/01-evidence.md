# Android 04-01 · 保留 ABI 和构建资产证据

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [03-03](../../android-03-catalog/issues/03-favorites.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核架构及资产证据保留。

## 交付

把 Kotlin 提供的有序 ABI 与进程架构分开。对原始文件名和同版信息建回放样本，区分显式架构、显式通用和未知。

## 验收

- [x] 无架构 APK 的旧展示字段不会变成设备兼容性证据。
- [x] 对同一发布版本打乱输入顺序后结果一致，Android 设备能力缺失可表达。

## Comments

### 2027-01-01 · 原始文件名和设备顺序通过

基线 `cd90ddbc`，被测 `c997f6aa`。Windows x64、Rust/Cargo 1.101.0、Tauri 2.13.0、JDK 24.0.2、NDK r29、adb 37.0.0。[环境及包摘要](../evidence/README.md)。

- `cargo test --locked -p yezi-assets` 47 通过，1 个写快照测试默认忽略。LocalSend 多架构、显式 universal、无标记、冲突标记、乱序和缺设备均回放。058 中 50 组含 APK 的发布对比原顺序与反转旧缓存，故意改错 arch 和 recommended，结果相同。
- `cargo test --locked -p yezi-core -p yezi-mobile --lib -- browse:: device::` 首轮核心 14、移动 6 通过，含 Kotlin 返回顺序、空列表、失败和超时。最终 `cargo test --locked --workspace` 2,860 通过、0 失败、58 默认忽略。
- Android 16 Yezi03 只读覆盖层，`adb shell getprop ro.product.cpu.abilist` 与[设备页](../evidence/emulator/device.png)、[真实详情 IPC](../evidence/emulator/probe.txt)同为 x86_64。[旧字段 ARM64 的 Mihon](../evidence/emulator/unknown.png)为待检查，未推荐。相同 x86_64 原生库接入[有序固定输入](../evidence/emulator/ordered.png)后首选 ARM64，[空列表](../evidence/emulator/empty.png)不选专用包。未连接 ARM64 真机，固定输入不代替实机验证。

### 2027-01-01 · 双轮复验通过

基线 `cd90ddbc`，开发交付 `13372fc9`，修复 `d0f7ccd7`、`9c32389f`。Windows 10 x64，Rust/Cargo 1.101.0，Tauri 2.13.0，JDK 24.0.2，NDK r29，adb 37.0.0。[完整环境与证据](../evidence/review/README.md)。

- `cargo test --locked -p yezi-assets -p yezi-core --lib -- android:: apk_ catalog_detail::browse` 最终资产 9、核心 18 过。修前同组配置分包被误选、APK 校验文件被进程架构和 .app. 拦截、9 份校验文件反转后修订值不同。修后同版正逆序键一致，索引保留被过滤的主分包，真实空清单与缺失证据分开。工作区资产 49 过、1 默认忽略，移动 Rust 14 过。
- Android 16 Yezi03 飞行模式，`adb shell getprop ro.product.cpu.abilist` 与[设备和缓存详情](../evidence/review/emulator/probe.txt)均为 x86_64。[无标记仍待检查](../evidence/review/emulator/unknown.png)。同一原生库的 Kotlin [有序数组](../evidence/review/emulator/ordered.png)首选 ARM64，[空数组](../evidence/review/emulator/empty.png)不选专用包。未连接 ARM64 真机，固定输入只验证桥接与排序。
