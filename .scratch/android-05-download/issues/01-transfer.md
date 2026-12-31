# Android 05-01 · 提取共享传输与摘要校验

Status: needs-triage

[本步规格](../spec.md) · [总规格](../../android-client/spec.md) · 前置 [04-03](../../android-04-assets/issues/03-selection.md)

## 交付

补充 ADR-0035 的下载职责划分。从桌面下载路径提取传输、镜像、流式摘要、进度和取消语义，桌面落盘与安装执行保留原路径。

## 验收

- [x] 本地 HTTP 样本覆盖重定向、截断、无长度、镜像及预期摘要缺失或错误。
- [x] 两个桌面端仍能下载、取消并接收终态，Android 依赖树没有重新引入桌面包。

## Comments

### 2027-01-01 · 共享传输和双桌面回归通过

基线 `52080d1a`，被测 `6c59317b`。Windows x64，Rust/Cargo 1.101.0，OpenSSL 3.5.5，Python 3.13，Tauri CLI 2.11.4，NDK r29。[全量命令、调用链与 APK 摘要](../evidence/README.md)。

- `cargo test --locked --offline -p yezi-net -p yezi-catalog -p yezi-model -p yezi-desktop --lib -- transfer:: github::detail_fetch digest:: downloader_ installer::download::` 64 通过。覆盖本地直连、镜像、302、无长度、截断、摘要缺失和错误、写失败、末块取消重试。另用 `python scripts/test-offline-https-manual-archive.py` 和 `python apps/mobile/tests/https_download.py` 跑两个回环 HTTPS 测试，各 1 通过。
- `cargo test --locked --offline --workspace --no-fail-fast` 2,883 通过、0 失败、59 默认忽略。Tauri IPC 与事件桥、GPUI 下载存储与队列、共享安装和仅下载、取消、镜像与滞后恢复通过。两个桌面默认包 build、Clippy 与 29 项架构检查通过。Tauri 前端带固定回执 2,592 通过。
- `cargo tree --locked --offline -p yezi-mobile --target aarch64-linux-android -e normal,build` 无桌面、插件或扫描 crate。x86_64 和 ARM64 调试包均实际编译、链接与检查。未在 macOS/Linux 原生宿主或 ARM64 真机运行，未用真实发行源。
