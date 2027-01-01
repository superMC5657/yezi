# Android 02-03 · 验证内置 Kotlin 调用和命令权限

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [02-01](01-workspace.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核原生桥权限与失败回退。

## 交付

仅暴露系统版本与 ABI 的只读调用。定义设备信息不可用的结果，检查移动命令白名单、WebView 权限和构建资源。

## 验收

- [ ] 真机读取结果与系统一致。异常和超时不会阻塞启动。
- [x] 合并后的 Manifest 只保留本步必要权限。APK 不含 Bun、叶子插件资源、插件命令或桌面更新器。

## Comments

### 2027-01-01 · 桥接、权限与资源通过，真机受阻

被测 `d6ffb473`、`9d6bd1bd`。Windows 10 x64，Rust 1.101.0、Tauri 2.13.0、Kotlin 2.3.10、OpenJDK 24.0.2、SDK 36、Build Tools 36.0.0、NDK r29、adb 37.0.0。最终两个 ABI 的[合并 Manifest](../evidence/emulator/arm64-manifest.xml)内容相同。

- `cargo test --locked --workspace` 中 device 两项通过，验证版本、ABI 顺序、空结果、拒绝和三秒超时。前端 `pnpm --dir apps/mobile check` 7 项通过，设备调用悬挂及失败不挡目录。模拟器中首次读数拒绝用调试文档模拟，重试返回实际系统值，见[截图](../evidence/emulator/probe-device-error.png)。
- `adb -s emulator-5578 shell getprop ro.build.version.release` 返回 16，`getprop ro.product.cpu.abilist` 返回 x86_64。真实 APK 的 device_info 通过内置 DeviceInfo.read 返回同序同值，[设备页](../evidence/emulator/finalDevice.png)一致。初期只声明 INTERNET 时飞行模式下 WebView 误报在线。加入 ACCESS_NETWORK_STATE 后实测离线，恢复联网自动刷新。其余仅 AndroidX 自有的签名级动态接收器权限。调试依赖引入的 ACCESS_LOCAL_NETWORK 已剔除，无安装、全量包查询、外存权限或文件共享入口。
- 在 apps/mobile 运行 `python tests/check_apk.py <apk> arm64-v8a` 和同命令 x86_64 通过。aapt2 读实际 APK，两个包各 6389 个 DEX 类，含 MainActivity、DeviceInfo 和启动资源类。assets 仅 tauri.conf.json，native 仅 libyezi_mobile.so，Tauri 活动授权只给本地 main 的 get_startup_snapshot、refresh_catalog、device_info。没有远端授权、任意 URL、路径、进程或叶子插件命令。`cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 不含 yezi-desktop、yezi-scanner、yezi-plugins、rfd、GPUI、桌面更新器或 OpenSSL。包内无 Bun 或叶子插件资源。
- 阻塞项为真机实测。启动前 `adb devices -l` 为空，之后仅本次隔离模拟器，Windows 枚举无 Android 或 ADB 设备。未执行 ARM64 系统读数与原生异常注入，超时及错误降级由自动化和受控 WebView 故障验证。

### 2027-01-01 · Kotlin 与权限复验通过，ARM64 真机受阻

固定基线 `abfa0fe8`，最终被测 `d192a8ff`。Windows x64、Rust 1.101.0、Tauri 2.13.0、Kotlin 2.3.10、OpenJDK 24.0.2、Build Tools 36.0.0、NDK r29、adb 37.0.0。两包均为 com.yezi.mobile.debug 0.4.3，命令见 02-01。

| ABI | APK 字节数 | libyezi_mobile.so 字节数 | APK SHA-256 |
| --- | ---: | ---: | --- |
| arm64-v8a | 75413584 | 70703504 | `df96f34e103b6f0b000a2f75038dff99949eb3157a28b09606a5996ab077e32a` |
| x86_64 | 74444429 | 69734352 | `e547367b0940ffac4e3bd88ea65ef41e6ddd254cf29141c0d24fb7aa6d48c6c5` |

- 每包构建后立即运行 `python tests/check_apk.py <apk> <ABI>`、`apksigner verify --verbose <apk>`、`zipalign -c -P 16 4 <apk>`，全部通过。各 6389 个 DEX 类含 DeviceInfo、MainActivity、启动资源类。原生库各一个，自适应与五档图标齐全。assets 仅 tauri.conf.json。生成的本地 main 权限只允许 get_startup_snapshot、refresh_catalog、device_info，无远端授权。
- `aapt2 dump xmltree <apk> --file AndroidManifest.xml` 两份输出 SHA-256 一致，最低 24、目标 36，禁止备份。只有 INTERNET、ACCESS_NETWORK_STATE 和本包签名级动态接收器权限，无安装、全量包查询或外存权限。`cargo tree --locked -p yezi-mobile --target aarch64-linux-android -e normal,build` 与 APK 检查未见桌面安装器、扫描器、桌面更新器、叶子插件或 Bun。未执行正式签名。
- `adb shell getprop ro.build.version.release` 和 `adb shell getprop ro.product.cpu.abilist` 返回 16、x86_64，和调试 APK 的 device_info 一致。调试文档中仅令一次设备命令返回拒绝，[设备不可用](../evidence/review/deviceFail.png)仍能返回首页读 12 条，重试后[显示系统实值](../evidence/review/deviceRetry.png)。`cargo test --locked -p yezi-mobile --lib` 10 项通过，含拒绝、缺值和超时。未注入 Android 系统内部故障，未验证 ARM64 真机读数。
