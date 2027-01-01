# Android 01 · 共享核心解耦

[总规格](../android-client/spec.md) · 无前置 · [下一步 02](../android-02-shell/spec.md)

## 后续回归

按 [ADR-0045](../../docs/adr/0045-mobile-platform-boundaries.md)，由 [09A-01](../android-09a-platform/issues/01-capabilities.md) 承接。共享核心与宿主测试保持无界面依赖。平台差异在目标装配处验证。

## 实施工单

- [01 · 记录桌面基线与 Android 工具链](issues/01-baseline.md)
- [02 · 隔离目标依赖与宿主识别](issues/02-targets.md)
- [03 · 拆分启动、事件恢复与关闭](issues/03-runtime.md)
- [04 · 验证 NDK 编译与最终链接](issues/04-link.md)
- [05 · 固化架构检查与双桌面回归](issues/05-regression.md)

**交付目标**　一个只依赖 `yezi-core` 的 Android 调用方可以链接启动、目录搜索、详情、收藏、事件和关闭路径。原有两个桌面客户端保持默认能力。本步不创建手机 UI、Gradle 工程或 APK。

## 需要拆开的依赖

基线 `4ac2b541`。Tauri 的 [run](../../apps/tauri/src-tauri/src/lib.rs) 和 GPUI 的 [main](../../apps/gpui/src/main.rs) 都经过 `CoreRuntime::prepare` 和 `bootstrap_prepared`。两端的搜索最终调用 `catalog().search_apps`，保留这条路径。

| 位置 | 现在的耦合 | 交付要求 |
| --- | --- | --- |
| [Cargo 清单](../../crates/yezi-core/Cargo.toml) | 三个桌面包无条件进入 Android 依赖树，测试特性也引用插件包 | 按目标操作系统隔离普通、构建及测试依赖。默认桌面构建无需新增参数 |
| [AppState](../../crates/yezi-core/src/lib.rs) 与 [运行时](../../crates/yezi-core/src/runtime.rs) | 安装锁、扫描根、插件会话、启动核对与关闭逻辑混在公共生命周期里 | 集中装配桌面专属状态和任务。移动端不创建插件目录、扫描线程、安装锁或桌面维护任务 |
| [门面](../../crates/yezi-core/src/services/facades.rs)、[启动快照](../../crates/yezi-core/src/services/startup.rs)、[事件流](../../crates/yezi-core/src/event_stream.rs) | 快照、设置和恢复读取安装器、更新及下载状态 | 公共读路径独立工作。桌面接口与序列化保持兼容。移动端不暴露尚未实现的操作，不能以成功空结果掩盖失败 |
| [资产宿主](../../crates/yezi-assets/src/rank.rs) 与[目录平台键](../../crates/yezi-model/src/catalog_models.rs) | 宿主探测依赖桌面安装器，Android 目标会得到 Unknown，目录原生标识则会回退到 Windows | 两处均识别 Android，读取 `identifiers.android`，缺失时返回空。保留桌面实测兼容架构。02 读取设备 ABI 列表，04 用于选包 |

## 实施顺序

1. 记录桌面基线和 Android 目标依赖树。锁定 Rust、SDK、NDK 版本和目标 API，明确选择一个 NDK。为目标配置 Clang、归档工具和链接器，避免把宿主机编译参数写入全局配置。参照 [Tauri 环境准备](https://v2.tauri.app/start/prerequisites/)。
2. 从 Cargo 到模块导出、状态构造、门面和退出逐层拆开。优先用 Cargo 目标依赖和模块级条件编译。公共层保留 SQLite、清单同步、网络、日志、推荐和事件。桌面独有操作仅在支持的目标装配，不引入空实现的插件宿主。
3. 通过 `BootstrapOptions` 注入应用私有数据、缓存与日志目录。目录失效返回明确错误，不写宿主默认目录。测试数据库初始化、缓存清理、离线种子、延迟同步和重复启动关闭。复用同一份公共初始化逻辑。
4. 核查 Android 的 `reqwest` 特性合并和 `openssl-sys` 来源，验证 TLS 与 bundled SQLite 的 NDK 构建。若需调整 TLS 后端，限定 Android 目标并验证桌面代理与证书行为。不得关闭证书验证。
5. 扩展 [架构测试](../../crates/yezi-core/tests/architecture_guards.rs)，按实际目标解析依赖，防止传递引入桌面包。加入仅依赖公共门面的最小链接样例，引用真实启动、查询和关闭路径，避免只构建未链接的 rlib。

## 验收

在仓库根运行，命令中的 Android 环境由上一步配置。下列 `android_core_smoke` 是 01-04 要交付的链接样例，首次记录基线时跳过样例命令。核心包的桌面开发依赖不能因构建样例进入 Android 目标。

```powershell
cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build
cargo tree --locked -p yezi-core --target aarch64-linux-android -e normal,build,dev --features test-isolated-config
cargo check --locked -p yezi-core --lib --target aarch64-linux-android
cargo build --locked -p yezi-core --lib --target aarch64-linux-android
cargo build --locked -p yezi-core --example android_core_smoke --target aarch64-linux-android
cargo test --locked -p yezi-core
pnpm install --frozen-lockfile
pnpm check
pnpm build
cargo build --locked -p yezi-tauri
cargo build --locked -p yezi-gpui
cargo test --locked -p yezi-tauri
cargo test --locked -p yezi-gpui
cargo test --locked --workspace
```

- [ ] Android 正常与构建依赖均不含 `yezi-desktop`、`yezi-scanner`、`yezi-plugins` 或 UI 框架。另查测试依赖与隔离配置特性，禁止借测试路径反向带入桌面实现。
- [ ] 目标编译、构建、最终链接分别成功。用 NDK 的 `llvm-readelf` 核对链接样例为 AArch64 ELF 和动态依赖。记录产物与工具链。设备运行留给 02。
- [ ] 隔离目录测试覆盖首次启动、离线搜索、缓存丢失、不可写目录、关闭时仍有请求、过期事件。失败后可恢复，桌面真实用户目录不被写入。
- [ ] Tauri 稳定版、GPUI 预览版分别验证启动快照、搜索、扫描、安装任务取消、插件启停、事件恢复和关闭。记录本机结果及其他桌面平台的 CI 结果。新失败阻断本步，基线已有失败单列复现证据。
