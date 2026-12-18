# Issue 43 · 安装与卸载路径同步 proof/SHA-256 哈希全量卸载至 `run_blocking`

Status: resolved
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

- [x] 审查确认 `engine.rs`、`uninstall.rs`、`catalog_detail.rs` 的 `async fn` 主体零同步大文件 SHA-256、零同步目录遍历、零同步 `std::fs::read_to_string`。
- [x] 新增回归测试：在单线程 Tokio runtime 或阻塞探测测试下执行 `install_app`（AppImage/单文件）与 `uninstall_app`，验证异步心跳任务不被大文件哈希阻塞。
- [x] `cargo test --locked -p yezi-desktop --lib -- installer::`、`cargo test --locked -p yezi-core --lib` 全绿。

## 边界与交付

不改变 proof 校验规则与卸载安全门禁。

## Comments

- 原始基线 `bf8c785b`：只加测试观察钩子，不改生产调度；单线程 Tokio 真实公共安装/卸载入口，等另一 Tokio task 在 proof 尚未返回时确认心跳。52 MiB ELF+AppImage 标识测试包（真实磁盘，不执行 AppImage/FUSE）：安装 1 次、卸载 2 次心跳超时，对应实际 SHA-256 约 0.74–0.94 秒（`43-baseline-heartbeat.log`，exit 101）。32 个子目录的真实 ZIP，追踪 8 MiB 资源读盘：原版安装和卸载各有 2 次心跳超时（`43-baseline-directory.log`，exit 101）。200 ms 仅为并发测试的最大等待窗口，不是延迟基准。
- 目录/单文件/AppImage/应用包及官方卸载身份、受保护目录/包归属、发布恢复、资源文件锁及哈希均由阻塞 worker 检查；授权门禁、SQLite 修订、原始备份和同卷无覆盖规则未更改。阻塞 job 继承原安装锁和嵌套暂存租约；取消等待不能让并发操作提前占用资源，也不提前删除 worker 正在核对的文件。
- 详情与下载选包用 worker 获取即时的系统能力快照，保留每次安装门禁的重新核对；未以 TTL 掩盖权限或系统包状态变化。安装下载使用独占随机暂存名；普通完成、出错或信号取消显式异步清理/转正，硬取消将清理调度到后台，panic/无运行时保留尽力兜底。客户端自更新共用相同临时文件守卫，原签名和发布顺序不变。
- 审查范围为安装/卸载与详情的同步大文件 SHA-256、目录遍历、系统能力读盘，不将已有 SQLite 短查询或事务处理误报为完全无同步 I/O。保留近原生产入口的 AppImage、便携目录、正常/取消、同名并发与租约用例。
- 最终 Desktop 单线程调度观察：AppImage 安装 8 次、卸载 4 次，目录资源安装 6 次、卸载 4 次，22 次真实 proof 全部在返回前收到心跳。文件最多仍耗时约 1.25 秒（AppImage）或 0.51 秒（目录资源），证明不阻塞 Tokio，不宣称哈希吞吐提升。Desktop 安装测试 358 通过、4 个原有忽略（`43-desktop-final.log`，exit 0），含 24 个并发独占暂存名、已有文件不覆盖、双层暂存与同应用锁跨取消保持、正常和取消清理。
- Core 全量：211 通过、11 个原有忽略（`43-core-final.log`，exit 0）；同一改动的自更新过滤组 13 通过（`43-self-update-final.log`，exit 0）。没有增加跳过项。冻结基线及逐文件源码 SHA-256 见 `43-frozen-overlay.sha256`。
- Windows GNU 使用云端隔离 MinGW，`cargo check --locked -p yezi-desktop --tests --target x86_64-pc-windows-gnu`（含 Windows SetupExe PE 嗅探 worker）exit 0（`43-windows-cross-final.log`）。Windows/macOS 原生权限、交互、Windows 路径占用及 macOS 原生 DMG 未运行；Linux 只覆盖其不依赖原生系统的夹具。
- 扩展严格 lint 的冻结基线先在未修改的 `yezi-recommend/src/text.rs:403` 停止。叠加主线已提交的 `5b7f3c33` 后，合并 `--all-targets -D warnings` 在本工单未修改的 `yezi-core/src/startup_maintenance.rs:97` 测试处报 `needless_borrows_for_generic_args`（`43-clippy-with-5b7f3c33.log`），未加忽略或把该文件混入 43。
- 实现与关联验证提交：`f29e2a42`。
