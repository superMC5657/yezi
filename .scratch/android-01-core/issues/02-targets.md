# Android 01-02 · 隔离目标依赖与宿主识别

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-01](01-baseline.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核目标依赖与宿主识别。

## 交付

调整 yezi-core 的目标依赖与测试特性，梳理 lib.rs、模型和服务导出。把桌面 InstallerHost 实现限制在桌面目标，移动目录通过 yezi-assets 取得宿主事实。

## 验收

- [x] 按目标检查普通、构建和测试依赖，三项桌面包均不得进入 Android 树。
- [x] Android 目标的 `TargetHost::current()`、`CatalogItem::current_platform_key()` 与 `get_native_identifiers()` 结论一致。混合平台样例只读 Android 包名，只有 Windows 文件名时返回空。桌面兼容架构和既有平台回退用例通过。

## Comments

### 2027-01-01 · 通过

核心被测提交 `9af294745ce6c6d5e948ee81202ba45cd6714573`，宿主与标识实现见 `52498ca8`。Windows 10 x64 MSVC，rustc/Cargo 1.101.0，NDK r29 API 24。使用普通桌面构建参数。Windows、Linux、macOS 保留 InstallerHost 和实测兼容架构，Android 走 CatalogHost 的 yezi-assets 默认实现。

- `cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build`、`cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build,dev --features test-isolated-config` 都通过。两树含 yezi-catalog，不含 yezi-desktop、yezi-scanner、yezi-plugins、Tauri、GPUI、native-tls 或 openssl-sys。本机日志 `Z:\rust_workplace\yezi-01-logs\final-{tree,devtree}.txt`。另跑 `cargo check --locked -p yezi-core --lib --target aarch64-linux-android --features test-isolated-config` 通过。
- `cargo test --locked -p yezi-model -p yezi-assets` 在上述宿主与标识改动上 104 通过、1 个快照生成器忽略。含 `android_identifiers_never_fall_back_to_desktop_executables`、`asset_host_agrees_with_catalog_platform` 和 `native_universal_and_confirmed_guest_order_across_desktop_host_facts`。混合输入仅取 Android 包名，移除 Android 后为空，Linux 回退、macOS 空结果与 Windows 文件名保持原行为。
- `cargo check --locked --tests -p yezi-model -p yezi-assets --target aarch64-linux-android --target armv7-linux-androideabi --target x86_64-linux-android --target i686-linux-android` 通过。四目标编译期断言实际目标宿主和平台键为 Android。标识选择逻辑在 Windows 运行，Android 设备执行留给 02，未把交叉编译计为设备运行。

### 2027-01-01 · 复审通过

被测 `ce576f5c`、`982a1651`、`14d56af6`，Windows 10 x64 MSVC，Rust/Cargo 1.101.0，NDK r29 API 24。日志根见 01-01。

- 交付版本追加 `cargo check --locked -p yezi-core --tests --target aarch64-linux-android --features test-isolated-config` 失败。库测试报 147 个编译错误，另有 4 个集成测试目标引用桌面实现或缺测试依赖，见 `r1-tests.log`。将公共测试依赖和隔离路径保留给 Android，桌面专属套件随目标装配，保留桌面执行。扫描目录设置在 Android 测试中通过 prepared_setting_value 断言拒绝该键。桌面仍按原规则验证值。
- `982a1651` 将目标系统映射统一到 yezi-model，目录与构建资产复用相同结果。`cargo test --locked -p yezi-model -p yezi-assets` 104 通过、1 忽略，覆盖混合标识、仅 Windows 标识及桌面兼容架构。`cargo check --locked --tests -p yezi-model -p yezi-assets --target aarch64-linux-android --target armv7-linux-androideabi --target x86_64-linux-android --target i686-linux-android` 通过，见 `fix1-model.log` 和 `fix1-abi.log`。
- `14d56af6` 同一 ARM64 核心测试编译命令带及不带隔离特性均通过。`cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build` 及改用 `-e normal,build,dev --features test-isolated-config` 两树通过，无 yezi-desktop、yezi-scanner、yezi-plugins、Tauri、GPUI、rfd、native-tls、openssl-sys。见 `final-arm.log`、`final-android-tests.log`、`final-tree.log`、`final-devtree.log`。未在设备运行这些断言。
