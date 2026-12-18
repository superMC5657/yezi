# Issue 43 · 安装与卸载路径同步 proof/SHA-256 哈希全量卸载至 `run_blocking`

Status: ready-for-agent
Blocked by: 42

[S13 · 安装恢复、扫描与错误分类](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [42](42-installer-recovery.md)。直接后续为 [46](../../14-conditional-rollout/issues/46-dbpool-rollout.md)（S14）。

## 目标与复现输入

1. `engine.rs:454,517,525,529,646-648,886,1068,1087,1093,1235` 直接在 `async fn` 中同步运行 `single_file::proof`（50–300MB AppImage 全文件 SHA-256）、`bundle::prove_for_installer`（遍历 `.app` 签名与 plist）、`uninstall::official_proof`（读注册表与哈希）、`deb::guard_legacy_import`、`tools::standalone_candidate`、`tempdir()`；
2. `uninstall.rs:527,584,589,591,601` 在 `async fn` 中同步调用 `installed_path_present`、`removal_files`、`protected::Files::checked`、`protected::owned`、`bundle::prove`；
3. `downloader_http.rs:280-282` 的 `TempFileGuard::drop` 在异步任务析构时同步 `std::fs::remove_file`；
4. `services/catalog_detail.rs:24-35` 在 `async fn` 中同步调用 `state.install_environment()`（Linux 读 `/var/lib/dpkg/arch` 与校验二进制信任）。

## 生产入口

- `crates/yezi-desktop/src/installer/{engine.rs,uninstall.rs,downloader_http.rs,capabilities.rs}`
- `crates/yezi-core/src/services/catalog_detail.rs:20-45`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 审视 `engine.rs` 与 `uninstall.rs` 全部 `async fn`，确保准备、提交、回滚过程、`official_proof`、`protected::Files::checked`、`bundle::prove`、`deb::guard_legacy_import` 与 `tools::*` 同步 FS/哈希操作统一在 `installer::run_blocking` 中运行。
2. 为 `capabilities::InstallEnvironment::local()` 增加进程内短 TTL 缓存或通过 `run_blocking` 异步获取，消除 `catalog_detail.rs` 每次打开详情阻塞 Tokio Worker。
3. 优化 `downloader_http.rs::TempFileGuard`：正常/取消路径先显式 `tokio::fs::remove_file` 清理并 disarm，仅保留同步 `drop` 作为 panic 兜底安全网。

## 实施验收清单

- [ ] 审查确认 `engine.rs`、`uninstall.rs`、`catalog_detail.rs` 的 `async fn` 主体零同步大文件 SHA-256、零同步目录遍历、零同步 `std::fs::read_to_string`。
- [ ] 新增回归测试：在单线程 Tokio runtime 或阻塞探测测试下执行 `install_app`（AppImage/单文件）与 `uninstall_app`，验证异步心跳任务不被大文件哈希阻塞。
- [ ] `cargo test --locked -p yezi-desktop --lib -- installer::`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

不改变 proof 校验规则与卸载安全门禁。

## Comments
