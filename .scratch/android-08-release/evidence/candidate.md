# 08-01 · 本地签名与复验

2027-01-01，Windows 10 19045 x64 MSVC。开发从 `dev-android` 的 `474ae06edba4255f0b31fb3cf79b7ccaebc7c2a8` 开始，起始工作树干净。独立测试身份 `1f75cdb8`，构建与检查器 `26d8c607`，四个签名包使用 `b439997f55b596758563636fde95dc982b2da6a5` 的产品文件（与提交前启动构建时相同）。`bb813f4a312ae4fcd12048f43d87ff0ee3e2c134` 固化 JNI 保留规则及对应检查，复验见下。

## 留存文件

**仅供隔离测试**。包名 `com.yezi.mobile.test`，启动器「叶子测试」，版本名 0.4.3，minSdk 24，compileSdk / targetSdk 36。安装版 Release，R8 开启，不可调试。双 ABI 文件用于两个模拟器和待补的真机矩阵。单 ABI 文件用于 ARM64 交接和 x86_64 性能对比，各自只有相应的原生库。

| 绝对路径 | ABI | 字节 | APK SHA-256 |
| --- | --- | ---: | --- |
| `C:\Yezi08\final\test-4004.apk` | arm64-v8a + x86_64 | 42,443,048 | `0a4c7d5eaaba5590d246fb2d786faf2469461cddd33705c8206641aea226b12f` |
| `C:\Yezi08\final\test-4005.apk` | arm64-v8a + x86_64 | 42,443,048 | `ee0a3fefee88e3b5ae76a3b0339eccf851d6c6ede682539da4df4e8fc8c68242` |
| `C:\Yezi08\final\arm64-4005.apk` | arm64-v8a | 20,889,822 | `037086bef35c3728fd931275504caabeee02d5009d54974e793b8b06b0eef614` |
| `C:\Yezi08\final\x64-4005.apk` | x86_64 | 22,880,475 | `22120fa9cb522bec0e23e7b83491a033f04cf97b088ec2b48fea1e8ceec411aa` |

四包唯一签名证书的 SHA-256 是 `bc2ac254ff500718402c91d65a9ba0d7b1f921183c3329665e020fd1e94fb23a`。来源为本轮 keytool 临时生成的本地 RSA 3072 测试证书，30 天有效。脚本完成后临时 PKCS12 已删除。不使用真实密钥，不修改桌面发布、标签和更新源，不提供正式分发物。重新执行脚本会生成另一组证书与摘要，不能从不同轮次混配升级。#4004 与 #4005 使用相同源码，验证同签递增构建的系统更新和数据保留，不覆盖历史数据库结构迁移。

## 环境和命令

Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、React 19、Vite 6.4.3、Tauri CLI 2.11.4、Rust/JS 2.13.0、Python 3.13、OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、NDK 29.0.14206865、Build Tools 36.0.0、adb 37。JVM 目标 17。保留原锁文件，以下是实测工作树字节的 SHA-256。

| 文件 | SHA-256 |
| --- | --- |
| Cargo.lock | `b315afe2dac2c8ac582186134a4ea50dd03723aad1a7d1c34319420bdfb2765a` |
| pnpm-lock.yaml | `aca3f22a570642d65970038f8e704f02eff93dfcf340f485279f3213dbf52740` |
| gradle-wrapper.properties | `7d4289d8bee6c1bb3b43ee14fe99d981262e3225d4e8fe6228095ac72e88ce6e` |
| gradle-wrapper.jar | `e996d452d2645e70c01c11143ca2d3742734a28da2bf61f25c82bdc288c9e637` |

1. [环境与安装指南](../../../docs/guides/android-shell.md)。使用 `pnpm install --frozen-lockfile --offline` 及本机已有存储。设置 JAVA_HOME、ANDROID_HOME、NDK_HOME，`CARGO_NET_OFFLINE=true`。仓库根 `python -B apps/mobile/tests/build_candidate.py C:\Yezi08\final 4005` 退出 0。复跑需用新目录。
2. 脚本在 apps/mobile 执行 `pnpm exec tauri android build --apk --target aarch64 x86_64`，再在原生工程执行 `gradlew.bat --offline :app:assembleUniversalRelease -x :app:rustBuildUniversalRelease -PabiList=arm64-v8a,x86_64` 以及单 ABI 变体。仅打包时复用第一次编译的库，每次读取打包结果核对 ELF 散列。Android 专用 Gradle 属性 `yeziTestVersionCode` 同时选择测试身份和构建码。签名前执行 `zipalign -c -P 16 4`，签后使用 `apksigner verify --verbose --print-certs`、aapt2、[验收脚本](../../../apps/mobile/tests/check_apk.py)与 Get-FileHash。见[检查输出](build.txt)和[权限、证书与负例](audit.md)。
3. 未采用的 #4003 在 API 24 启动崩溃，终止该轮后续构建，重建修复版测试包对。首次检查 x86_64 时逐字查找 device_info 失败，Release 将比较拆成两条立即数。改查完整权限串、生成授权与注册表并在两台设备读取系统信息。Kotlin 生成代码含弃用警告，Gradle 提示将来与 9.0 不兼容。
4. 在独立回放目录复现缺少未跟踪的 proguard-tauri.pro 时启动失败。日志报 `NoSuchMethodError: MainActivity.getPluginManager()`。`bb813f4a` 固化相同方法签名，增加 SDK dexdump 验收。以 `git archive b439997f` 的原生工程和共享资源为底，复制本次生成的 Kotlin、Tauri 配置和两份已核对的原生库，只使用已提交的 proguard-rules.pro，在 `C:\Yezi08\clean` 运行同一 Gradle 重打包命令。结果[按条目比对](compared.txt)，所有未签名输入条目与已签 #4005 内容相同，差集仅三个签名条目。该复测复用了 Kotlin 生成文件和 ELF，未从空 SDK 重跑 Rust 编译。
5. 最终 `python -B apps/mobile/tests/test_check_apk.py` 7/7。四包逐一按[指南](../../../docs/guides/android-shell.md)核对版本、签名、散列与 ABI 均退出 0，新 JNI 检查能拒绝同一台设备上曾启动失败的回放包。安装结果见 [API 24](api24.md) 和 [API 36](device/README.md)。

## 构建缓存隔离

`4916265d` 增加回放标识检查并在指南要求回放副本使用独立 CARGO_TARGET_DIR。此前普通调试包与临时源码副本共享目标目录，只重链移动 crate，`check_apk.py` 检出临时回环和样本包标识，按预期拒绝。仅重新生成部分缓存时两次 E0463 分别指向 yezi-recommend 和 yezi-db。将本轮回放在 x86_64 调试目标生成的对应 Cargo 指纹移到 `C:\Yezi08\stale`，重新编译依赖后 `pnpm exec tauri android build --debug --apk --target x86_64` 和检查器均退出 0。普通调试包仍为 com.yezi.mobile.debug，43 个具名包与 20 个命令。普通 `pnpm exec tauri android build --apk --target x86_64` 输出未签名 com.yezi.mobile 0.4.3 #4003，库与 #4005 同 ABI 库逐字节一致。两种普通库均无临时 CA、org.yezi.fixture 或回环端点。四个签名文件用最新检查器及留存摘要再次检查全部通过。结束时 `adb devices -l` 为空，HTTPS 服务停止且临时私钥已清理。
