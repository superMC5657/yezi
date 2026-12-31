# Android ARM64 共享核心构建

[独立检查](../../.github/workflows/android-core.yml)验证 `yezi-core` 与只调用公共门面的 [android_core_smoke](../../crates/yezi-core/examples/android_core_smoke.rs)。产物是供链接验证的命令行可执行文件。成功构建不能证明设备启动、APK 安装或联网成功。

## 工具链

在仓库根执行，使用 Python 3、Rust/Cargo 1.101.0、Android SDK 命令行工具与 NDK r29（29.0.14206865）。`ANDROID_HOME` 指向 SDK 根目录，`sdkmanager` 位于 SDK 的命令行工具 `bin` 下。宿主还要能运行桌面核心测试。Windows 需要 MSVC，Linux 需要 C 工具链、pkg-config 和 OpenSSL 开发包。

```powershell
rustup toolchain install 1.101.0 --profile minimal --target aarch64-linux-android
sdkmanager "ndk;29.0.14206865"
```

本地环境有 SDK Platform 36 revision 2、Build Tools 36.0.0。核心只使用 NDK 的 ARM64 API 24 sysroot，此处的 API 级别不决定应用的最低版本。

## 独立检查

在新的 PowerShell 进程执行。临时构建目录使本轮验证不复用桌面或其他 NDK 的产物。Linux 下也可在已选定该 Rust 工具链的环境直接执行相同的 Cargo 命令和 `python3 scripts/check-android-core.py`。

```powershell
$env:RUSTUP_TOOLCHAIN = "1.101.0"
$env:CARGO_TARGET_DIR = Join-Path ([IO.Path]::GetTempPath()) ("yezi-arm64-" + [guid]::NewGuid())
cargo test --locked -p yezi-core --test architecture_guards android_target
cargo run --locked -p yezi-core --example android_core_smoke -- (Join-Path ([IO.Path]::GetTempPath()) ("yezi-smoke-" + [guid]::NewGuid()))
python scripts/check-android-core.py
```

第二条 Cargo 命令在宿主机离线启动一次。样例接收尚不存在的绝对目录，创建根目录并注入数据、缓存和日志路径。宿主离线运行关闭后台任务和内置日志，子目录按需创建。Android 启动时逐个创建并验证三个目录。默认从内置种子搜索 LocalSend，检查本地详情、收藏和事件后关闭。仅在显式传入 `--fetch-detail` 时请求远端详情，独立检查不使用此参数。

[检查脚本](../../scripts/check-android-core.py) 只在子进程中设置 `CC_aarch64_linux_android`、`CXX_aarch64_linux_android`、`AR_aarch64_linux_android` 及对应的 Cargo 目标链接器与参数。C/C++ 使用 NDK 的 `aarch64-linux-android24-clang` / `clang++` 包装器和 `llvm-ar`。最终链接直接调用 Clang 并传入 `--target=aarch64-linux-android24`，避免 Windows 命令脚本的长度限制。无需修改全局 Cargo 配置，也不要给 Android 指定宿主机的 `OPENSSL_DIR` 或 SQLite 库。

脚本在检查 TLS 和 SQLite 特性后，依次编译模型和资产测试、分别检查默认和隔离配置、编译 ARM64 核心测试（含私有路径、快照和滞后恢复）、构建默认核心库、链接样例。最后用 NDK 的 `llvm-readelf -h -l -d` 验证 ELF64、AArch64、`/system/bin/linker64` 以及动态依赖是否在该 API 的系统库中。`llvm-nm` 核查 SQLite、启动、搜索、详情、收藏、事件与关闭符号，并拒绝桌面安装历史清理符号。产物位于 `<target-dir>/aarch64-linux-android/debug/examples/android_core_smoke`。

## 私有目录与生命周期

Android 调用方须在 `BootstrapOptions` 中分别指定 data_dir、cache_dir、log_dir。三者都要是可写的应用私有绝对路径。数据库打开失败时返回错误，不切换到内存数据库。内置日志器由运行时持有，关闭并释放运行时及事件订阅后可在同一进程重新绑定日志目录。已有外部日志器时应关闭 init_logger 并自行管理日志。

## 依赖排查

```powershell
cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build
cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build,dev --features test-isolated-config
cargo tree --locked -p yezi-core --target aarch64-linux-android -e features -i reqwest@0.12
cargo tree --locked -p yezi-core --target aarch64-linux-android -e features -i libsqlite3-sys
```

- Android 普通、构建和测试依赖中都不应出现桌面安装器、扫描器、插件或界面框架。检查实际目标的依赖树，工作区锁文件还包含桌面依赖。
- `yezi-net` 在 Android 启用 reqwest 的 `rustls-tls-webpki-roots`，按内置根证书验证证书链和主机名，不读取用户安装的系统 CA。桌面仍启用 reqwest 默认特性和原有的代理策略。Android 树出现 `openssl-sys` 时沿反向依赖检查是否有调用方开启了 `default-tls`。
- `rusqlite` 使用 `bundled`，`libsqlite3-sys` 由 NDK 编译并静态链接。动态依赖中不应出现 SQLite 或 OpenSSL。
