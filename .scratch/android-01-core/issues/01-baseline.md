# Android 01-01 · 记录桌面基线与 Android 工具链

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 无

## 交付

在同一提交上运行本步列出的桌面检查，保存两壳默认特性、独立构建结果及已有失败。列出 Rust 目标、NDK 版本、目标 API、SQLite 和 TLS 传递依赖。

## 验收

- [x] 在独立进程中配置 NDK，记录 ARM64 首次编译结果与第一个失败点。
- [x] 基线区分现有失败与新失败，普通桌面命令不依赖 Android 环境变量。

## Comments

### 2027-01-01 · 开发基线

被测提交 `aa283a8d7bc1f7f0c7da9003804bf932ea28df84`，从本地 `dev-android` 单独检出，未采用规格中的历史 SHA。Windows 10 19045 x64，rustc 1.101.0 (4fe83d837)，Cargo 1.101.0 (6b5fa4792)，宿主 `x86_64-pc-windows-msvc`，Node 24.14.0，pnpm 10.33.0。两壳均经 `prepare → bootstrap_prepared`，Tauri 的 commands 与 GPUI 的 AppStore 都调用 `catalog().search_apps`。默认 Tauri stable 使用原 updater，未开 `core-client-update`。GPUI preview 未指定通道覆盖。核心 `default = []`。

桌面独立进程清除 ANDROID_HOME、ANDROID_SDK_ROOT、ANDROID_NDK_HOME、NDK_HOME，不设置交叉编译变量。以下计数汇总各测试程序，含文档测试。

| 命令 | Windows 结果 |
| --- | --- |
| `pnpm install --frozen-lockfile`、`pnpm check`、`pnpm build` | 全通过，198 个测试文件，2591 通过、1 跳过 |
| `cargo build --locked -p yezi-tauri`、`cargo build --locked -p yezi-gpui` | 分别通过 |
| `cargo test --locked -p yezi-core` | 393 通过、7 忽略 |
| `cargo test --locked -p yezi-tauri` | 44 通过、4 忽略 |
| `cargo test --locked -p yezi-gpui` | 715 通过、11 忽略 |
| `cargo test --locked --workspace` | 2808 通过、58 忽略 |

**环境失败与复验**　首次为隔离 APPDATA 和 LOCALAPPDATA 使用了 `Z:/rust_workplace/yezi-01-logs/base-{roaming,local}` 写法。核心和工作区均在安装测试处失败（322 通过、38 失败、4 忽略）。单跑同一基线测试二进制 `--exact installer_e2e_tests::consent_regressions::an_imported_program_in_the_shared_directory_updates_only_its_own_file`，保持 TEMP 不变，正斜杠复现“路径不安全、不可访问或文件身份已变化”，改为反斜杠通过。表内复测使用反斜杠的隔离路径，TEMP/TMP 也指向独立 tmp。未更改路径校验。原始记录在本机 `Z:\rust_workplace\yezi-01-logs\base*.txt`，复测前缀 `baseZ-`。

**目标基线**　SDK Platform 36 rev 2、Build Tools 36.0.0。已装 NDK 28.2.13676358 与 29.0.14206865，明确使用后者 r29，ARM64 API 24。rustup 已有 aarch64、armv7、i686、x86_64 四个 Android 目标。独立 PowerShell 进程使用 r29 的 `toolchains/llvm/prebuilt/windows-x86_64/bin`，目标变量 `CC_aarch64_linux_android` 和 `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` 取 `aarch64-linux-android24-clang.cmd`，CXX 同目标 clang++，AR 取 llvm-ar.exe。

- `cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build` 与 `-e normal,build,dev --features test-isolated-config` 均含 yezi-desktop、yezi-scanner、yezi-plugins。追加检查 `-e features -i reqwest@0.12` 和 `-e features -i libsqlite3-sys`，rusqlite 0.32.1 → libsqlite3-sys 0.30.1 启用 bundled，reqwest 0.12.28 默认 TLS → hyper-tls 0.6.0 / native-tls 0.2.18 → openssl-sys 0.9.118。
- `cargo check --locked -p yezi-core --lib --target aarch64-linux-android` 首次退出 101，首个失败是 openssl-sys 找不到目标 OpenSSL（`base-arm.txt`）。基线未链接尚不存在的示例，目标构建和最终链接见 01-04。未推送或触发远端 CI，其他宿主平台没有本提交实测。
