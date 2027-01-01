# Android 01-04 · 验证 NDK 编译与最终链接

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [01-03](03-runtime.md)

**后续回归**　[09A-01](../../android-09a-platform/issues/01-capabilities.md) 复核Android ARM64 编译与链接。

## 交付

解决目标专属 TLS 与 SQLite 构建问题，在 `crates/yezi-core/examples/android_core_smoke.rs` 增加只调用公共门面的最小链接样例。保持桌面工作区测试可构建。把工具链和可重复命令写入 `docs/guides/` 并在 `docs/README.md` 登记。

## 验收

- [x] 从干净环境完成目标 check、build 和样例链接，记录 readelf 的机器类型和动态依赖。
- [x] 样例实际引用启动、搜索、详情、收藏、事件订阅和关闭，链接器不能把这些路径当作未使用代码移除。TLS 证书检查保持启用，无宿主库误链接。

## Comments

### 2027-01-01 · ARM64 最终链接通过

被测核心 `9af294745ce6c6d5e948ee81202ba45cd6714573`。Windows 10 x64 MSVC、Python 3.13.0、rustc/Cargo 1.101.0、SDK Platform 36 rev 2、NDK r29 29.0.14206865、Clang 21.0.0、ARM64 API 24。使用[构建指南](../../../docs/guides/android-core.md)的子进程配置。开发中曾在构建进行时引入 tempfile，旧 Cargo 进程报 E0433。确认清单后在全新 `CARGO_TARGET_DIR=Z:\rust_workplace\yezi-01-logs\arm-9af29474` 以 `CARGO_BUILD_JOBS=6` 运行 `python scripts/check-android-core.py`，退出 0。完整记录在同级 `final-arm.txt`。

| 阶段 | 实测 |
| --- | --- |
| `cargo check --locked -p yezi-core --target aarch64-linux-android --lib` | 默认及追加 `--features test-isolated-config` 均通过 |
| `cargo build --locked -p yezi-core --target aarch64-linux-android --lib` | 通过，bundled SQLite 和 Rustls 均由目标工具链构建 |
| `cargo build --locked -p yezi-core --target aarch64-linux-android --example android_core_smoke` | 通过，产物 `aarch64-linux-android/debug/examples/android_core_smoke`，58,503,232 字节 |
| NDK `llvm-readelf -h -l -d` | ELF64，AArch64，解释器 `/system/bin/linker64`，NEEDED 仅 libdl.so、libm.so、libc.so，全部来自该 API 系统库名单 |
| NDK `llvm-nm -C --defined-only` | 核实 bootstrap、startup_snapshot、search_apps、get_app_details、add_favorite、CoreEventStream::new、shutdown、sqlite3_open_v2 均保留 |

- 产物 SHA-256 为 `8908d7334e256256ac116948ca2294c2b7643b4d29f3d79d77ea0c0094bb7848`。样例只导入 std 与 yezi_core。默认读本地详情摘要，完整详情由运行参数 `--fetch-detail` 控制，本轮没有请求远端。
- `cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build --prefix none -f "{p} {f}"` 确认 reqwest 0.12.28 开启 rustls-tls-webpki-roots，libsqlite3-sys 0.30.1 启用 bundled，无 native-tls、openssl-sys。桌面 reqwest 特性保持不变。Windows `cargo test --locked -p yezi-net --lib proxy::` 22 通过。设置进程级 OPENSSL_CONF 修复本地工具配置后，`python scripts/test-offline-https-manual-archive.py` 用临时 CA 和回环服务器通过。额外以不同 CA 做反向对照，连接被拒，服务端收到 0 个 HTTP 请求，见同级 `tls-negative.txt`。未修改系统信任库。
- 设备运行、Android TLS 握手、APK 和签名均未执行。本步只验证目标编译与链接，宿主运行见 01-05。

### 2027-01-01 · 复审通过

`14d56af6fd13ba74f4d0bc0b52ce2f0bef6aa9b3`，Windows 10 x64 MSVC，Rust/Cargo 1.101.0、Python 3.13.0、SDK 36 rev 2、NDK 29.0.14206865、Clang 21.0.0，aarch64-linux-android API 24。按指南设置独立构建目录 `Z:\rust_workplace\yezi-01-review-ce576f5c\final-14d56af6`，`CARGO_BUILD_JOBS=6`，`CARGO_NET_OFFLINE=true`，`python scripts/check-android-core.py` 退出 0。复审根目录 `final-arm.log` 保留命令和 readelf 原文。

- ARM64 库默认及隔离特性检查、模型与资产测试编译、核心测试编译、默认库构建、`cargo build --locked -p yezi-core --target aarch64-linux-android --example android_core_smoke` 各自通过。reqwest 0.12.28 启用 rustls-tls-webpki-roots，libsqlite3-sys 0.30.1 使用 bundled。
- `aarch64-linux-android/debug/examples/android_core_smoke`，58,577,544 字节，SHA-256 `f369a38d85f818a9e9b187329863e16d76d5727e4a524d69eb2c88350648b4b3`。`llvm-readelf -h -l -d` 显示 ELF64 AArch64、/system/bin/linker64，NEEDED 仅 libdl.so、libm.so、libc.so。`llvm-nm -C --defined-only` 确认启动、快照、搜索、完整详情、收藏、事件、关闭与 SQLite 符号均保留，无桌面历史清理符号。
- Windows `982a1651` 用 Git for Windows OpenSSL 3.5.5 及其进程级 OPENSSL_CONF 运行 `python scripts/test-offline-https-manual-archive.py`，固定回环镜像 1 项通过。另用开发夹具的本地副本 `python "$logs\tls-negative.py"` 做错误 CA 对照，内部请求按预期失败，服务端 0 个 HTTP 请求，对照退出 0。未修改系统信任库。Android 设备 TLS 握手未执行，不能由链接推断。
