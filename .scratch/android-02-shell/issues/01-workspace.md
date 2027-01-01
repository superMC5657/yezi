# Android 02-01 · 建立独立移动工程

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-05](../../android-01-core/issues/05-regression.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核移动工程与目标装配。

## 交付

补充工作区与品牌 ADR，记录应用身份、系统版本和构建环境。创建 apps/mobile 的 React、Tauri 2 与 Android 工程，复用仓库品牌资源。

## 验收

- [x] 移动端独立生成 ARM64 调试 APK，检查原生库和图标。
- [x] 根 pnpm 脚本、Cargo 默认成员和桌面发布脚本仍指向两个桌面应用。无 Android SDK 的桌面环境仍可运行 `cargo test --locked --workspace`，移动壳的 Android 构建脚本、依赖及入口按目标隔离。

## Comments

### 2027-01-01 · 工程与构建通过

从 `dev-android@abfa0fe8` 开发。被测移动壳 `d6ffb473`，最终代码 `9d6bd1bd` 只追加原生系统栏跟随。Windows 10 19045 x64 MSVC，Rust/Cargo 1.101.0，Node 24.14.0，pnpm 10.33.0，Tauri CLI 2.11.4、Rust/JS 2.13.0，OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、SDK 36、NDK 29.0.14206865。身份与图标见 [ADR-0044](../../../docs/adr/0044-android-shell.md)，完整复现见[指南](../../../docs/guides/android-shell.md)。

- 根 `pnpm install --offline --frozen-lockfile` 通过，工作区三项目。仅由 apps/mobile 执行 `pnpm exec tauri android dev` 和 `pnpm exec tauri android build --debug --apk --target aarch64`。前者自动安装、启动 x86_64，后者产出 src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk，75,397,304 字节。另用 `--target x86_64` 构建 74,431,765 字节的包。[哈希与安装记录](../evidence/emulator/README.md)。
- `python tests/check_apk.py <apk> arm64-v8a` 与 x86_64 版通过。ARM64 唯一原生库 libyezi_mobile.so 为 70,687,224 字节。NDK `llvm-readelf -hd` 确认 ELF64 DYN AArch64，只动态链接 libandroid、libdl、liblog、libm、libc。自适应图标和五档 PNG 来自 assets/brand/icons/android，模拟器[启动器](../evidence/emulator/launcher.png)可见绿色新芽。两包均通过 Build Tools 36.0.0 的 `apksigner verify` 和 `zipalign -c -P 16 4`。
- 清除 Android SDK/NDK、JAVA_HOME 环境变量，用独立的 APPDATA、LOCALAPPDATA、TEMP、TMP 运行 `cargo test --locked --workspace`，2828 通过、0 失败、58 忽略。相对 01 的 2819 新增移动会话和设备桥 9 项。两次全量成功，含扩展后的薄壳与资源守卫。`cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo build --locked -p yezi-tauri`、`cargo build --locked -p yezi-gpui`、根 `pnpm build` 与 `pnpm check` 均通过，桌面前端 198 文件、2591 通过、1 跳过。根脚本、默认成员与两个发布工作流未变。
- 初轮 pnpm 离线解析缺 CLI 索引，沿用锁定版本并冻结安装。宿主测试修复 String 比较和 Tokio 测试时钟后通过。目录守卫遇 Windows 文件占用，临时目录移出仓库后完整通过。Kotlin 跨盘增量缓存异常已在移动工程关闭该缓存。并行打包曾争用 DEX 输出，残缺 APK 因缺 androidx.startup.R$string 崩溃，执行 `gradlew.bat :app:clean` 并串行重建，检查脚本覆盖此类缺失。CLI 使用配置中的调试后缀，首轮预编译无后缀的包未安装。
- 未跑 Linux、macOS、旧版 Android 和正式签名，无 ARM64 设备，未推送、未发布。桌面回归为移除 Android 环境变量的宿主进程，本机物理磁盘仍装有 SDK。

### 2027-01-01 · 两轮复审，工程与桌面回归通过

固定基线 `abfa0fe8`，开发交付 `56ae5083`，第一轮 `2e396416`，最终被测 `d192a8ff`。Windows 10.0.19045 x64 MSVC，Rust/Cargo 1.101.0、Node 24.14.0、pnpm 10.33.0、Tauri CLI 2.11.4、OpenJDK 24.0.2、Gradle 8.14.3、AGP 8.13.2、Kotlin 2.3.10、SDK 36、NDK 29.0.14206865。

- 在 apps/mobile 串行运行 `pnpm exec tauri android build --debug --apk --target x86_64` 和 `pnpm exec tauri android build --debug --apk --target aarch64`。每次从 src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk 分开保存。最终包由 02-03 核对，ARM64 为 ELF64 DYN AArch64，系统依赖仅 android、dl、log、m、c。x86_64 新装及开发服务器见 02-04。
- 隔离 APPDATA、LOCALAPPDATA、TMP、TEMP，在宿主测试进程移除 SDK、NDK、JAVA_HOME 和 Android 工具路径。`cargo test --locked --workspace` 最终汇总 2829 通过、0 失败、58 忽略，含架构守卫 29 项。Tauri IPC 和 GPUI AppStore 启动、扫描、下载取消、事件积压恢复用例通过。`cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo build --locked -p yezi-tauri`、`cargo build --locked -p yezi-gpui` 通过。实际磁盘仍有 SDK。
- 失败与恢复记录在本地 `.dev/android02-review/workspace*.log`。前两次隔离变量混用斜杠，两处临时目录均有 38 个桌面安装器用例报路径身份错误。保持第二处目录，改为 Windows 反斜杠后，先单测失败项，再跑工作区。第三次核心库通过，资源守卫检出本轮临时 Demo 带有新芽 SVG。将 Demo 移到仓库外后第四次全部通过。未改守卫或桌面安装器。
- `2e396416` 的根 `pnpm check` 为 198 文件、2591 通过、1 跳过，`pnpm build` 通过。Tauri 图标 27 项通过，jsdom 记录缺少 Canvas 上下文，另用 Chromium 对照。第二轮无桌面改动。根脚本、默认成员及桌面发布工作流保持桌面目标。未跑默认忽略项、Linux、macOS 和远端 CI，无对应宿主且未推送。
