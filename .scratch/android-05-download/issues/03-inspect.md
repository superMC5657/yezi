# Android 05-03 · 核对实际包信息

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-02](02-tasks.md)

## 交付

Kotlin 只检查本次受控 APK，返回包名、版本、签名信息、最低 API、分包和原生库事实。核心结合目录映射及设备能力作结论。

## 验收

- [x] 自有测试包覆盖无原生库、错 ABI、伪装文件、错误包名、分包及无法读取的元数据。
- [x] 摘要通过仍须精确匹配 [04 的包名依据](../../android-04-assets/spec.md)。无预期摘要、摘要冲突和包身份未知呈现不同结论。缺少包名时不能用 APK 自报值反向建立可信映射。

## Comments

### 2027-01-01 · 真实归档与核心判定通过

基线 `52080d1a`，被测 `6c59317b`。JDK 24.0.2、Kotlin 2.3.10、SDK 36、NDK r29、Rust 1.101.0。[完整步骤](../evidence/README.md) · [读取器回执](../evidence/emulator/reader.txt)。

- `python apps/mobile/tests/apk_samples.py <新目录> --package org.localsend.localsend_app --mib 4 --classes <universalDebug 输出>`，仅安装独立读取测试程序。Yezi03 API 36 x86_64 执行 `adb shell am instrument -w org.yezi.readertest/.ReaderTest`，10 场景通过。覆盖无原生库、ARM64 库、错包名、独立分包、依赖分包、minSdk 37、缺签名、破损、伪装、越界尝试。
- 首次叶子内读取错取 WebView 清单。使用独立资源名后，含真实 WebView 的测试程序及叶子应用均通过。下载自有样本[包名、版本 2.5.0、签名、API 和 ABI 实图](../evidence/emulator/verified.png)。样本只读，未安装。系统拒读场景只用于解释阻断。
- 工作区测试中 apk_inspection 3 通过，04 包名来源、冲突与失效回归通过。另跑 `python apps/mobile/tests/https_download.py`，摘要正确且实际包名错误仍阻断。没有可信包名时仅浏览，不用归档反向授权。实测[无摘要](../evidence/emulator/unverified.png)、[冲突](../evidence/emulator/conflict.png)和[无法取得](../evidence/emulator/unavailable.png)结论不同。未跑 API 24、ARM64 真机或与已安装版本的签名兼容检查。
