# Android 05-03 · 核对实际包信息

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [05-02](02-tasks.md)

**后续回归**　[09A-02](../../android-09a-platform/issues/02-browse.md) 复核实际包身份和不匹配提示。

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

### 2027-01-01 · 两轮复验

固定基线 `52080d1a`，交付 `0e78be26`，修复 `f8a5e2cb`、`56716e48`，最终测试对象 `56716e48`。[工具链、失败记录及完整命令](../evidence/review/README.md) · [宿主回执](../evidence/review/host.txt) · [设备回执](../evidence/review/emulator/README.md)。

- 通过。OpenJDK 24.0.2、Kotlin 2.3.10、SDK 36、NDK r29、API 36 x86_64 隔离模拟器。`python apps/mobile/tests/apk_samples.py <新目录> --package org.localsend.localsend_app --mib 4 --classes <universalDebug 输出>` 后只安装 reader-test.apk，`adb -s emulator-5578 shell am instrument -w org.yezi.readertest/.ReaderTest` [12 项通过](../evidence/review/emulator/reader.txt)。新增错放 ARM64 库和截断 ELF 文件头，另含无原生库、分包、最低版本过高、无签名、伪装和破损。
- Rust 1.101.0 工作区 apk_inspection 3 项及 04 包名映射通过。广场、合集、应用及安装深链使用固定解析输入。缺少可信包名不授权，签名未知、错 ABI 和系统版本过低分别阻断。`python apps/mobile/tests/https_download.py` 中摘要相符但包名错误仍拒绝。模拟器同一受控发布分别得到未校验、冲突、暂时无法核实、摘要不符和核验相符。
- 未执行 API 24、ARM64 真机、加载候选原生库、与已装版本签名兼容或系统安装。归档证书指纹只说明该文件。
- 补充实测。8,534 字节的错包名夹具在选包阶段没有候选。保留原有体积判定，在仓库外给测试包追加固定载荷再签名，另构造足够大的破损和伪装文件。受控 HTTPS 实际下载后，[错包名](../evidence/review/emulator/wrong.png)、ARM64 专用库、两种拆分依赖、最低 API 37、错放库、截断库、破损、无签名和伪装共 10 个样本都在摘要相符时被阻断。设备上无签名样本由系统拒读，记录为 invalid_apk。
