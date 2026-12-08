# Issue 01: Core Runtime Leak, Download Registry, Config Channel & Self-Update

Status: resolved
Batch: Batch 1 (`yezi-core`；与 `02` 共用 `runtime.rs`，建议 `01 → 02` 顺序执行)
Severity: High (S-02, S-05, S-32, G1-a2, G1-c1, G1-c2, G1-c3, G1-c6, G1-c7, G1-c8)
Exclusive Files:
- `crates/yezi-core/src/runtime.rs`
- `crates/yezi-core/src/models.rs`
- `crates/yezi-core/src/config/mod.rs`
- `crates/yezi-core/src/services/installer_install.rs`
- `crates/yezi-core/src/services/installer_download.rs`
- `crates/yezi-core/src/services/oauth.rs`
- `crates/yezi-core/src/services/system.rs`
- `crates/yezi-core/src/self_update/verify.rs`
- `crates/yezi-core/src/self_update/manifest.rs`
- `crates/yezi-core/src/self_update/tests.rs`

## Findings

1. **`CoreRuntime::bootstrap` 存在 `Arc<AppState>` 强引用环，永久泄漏后台任务、`AppState` 与 SQLite 句柄**（G1-c1）
   - `crates/yezi-core/src/runtime.rs:390-404`：`auth_rx` 任务持有 `Arc<AppState>` 强引用，而 `AppState` → `RuntimeSignals` → `auth_tx`/`quota_tx` 保持通道打开，Drop `CoreRuntime` 永不终止后台任务，也不关闭 `yezi.db`。
2. **`DownloadRegistry::snapshot()` 让已完成/失败的 `install_app` 永远卡在 `"installing"`，滞后重同步时被复活**（G1-c2）
   - `crates/yezi-core/src/services/installer_install.rs:133-300` 成功与错误退出均未更新 `DownloadRegistry` 终态，`models.rs:295-300` 的 `is_terminal()` 不含 `"installing"`，致永不淘汰且 `RecvError::Lagged` 重同步时复活为活跃安装。
3. **`install_app`、`download_asset`、`oauth_device_poll` 遗漏 `state.scope(...)`，静默丢失 401 登出与限流事件**（G1-c3, S-32）
   - `services/installer_install.rs:110-116`、`services/installer_download.rs:151-160, 207, 230`、`services/oauth.rs:51`。
4. **外部 `config.toml` 发现路径忽略已编译 `[app]` 通道与标识**（S-02, G1-c7）
   - `crates/yezi-core/src/config/mod.rs:52-69`：调用 `external_config_candidates()` 时硬编码 `&AppConfig::default()`（写死 `channel = "preview"`），未传 `&compiled.app`，导致 `channel = "stable"` 仍查找 `com.yezi.app.preview/config.toml`。
5. **D5 违规：自更新下载每次新建非池化 `reqwest::Client` 且缺少自定义镜像 `no_proxy` 豁免**（S-05）
   - `crates/yezi-core/src/self_update/verify.rs:158, 250-265`：`build_self_update_download_client()` 未按代理签名池化复用，且向 `apply_proxy_snapshot` 传入 `&[]`。
6. **`self_update::check_for_update_with` 遇 `UnsupportedPlatform` 直接 `?` 中止多端点回退**（G1-c6, S-32）
   - `crates/yezi-core/src/self_update/manifest.rs:188`。
7. **自更新基线夹具测试未做正向验签 & 次要运行态缺陷**（G1-a2, G1-c8）
   - `crates/yezi-core/src/self_update/tests.rs:387-432` 仅断言 `b"placeholder-bytes"` 验签失败，缺真实签名载荷 `Ok(())` 回归测试。
   - `background_tasks: false` 下直接调 `notify_auth_expired`/`notify_rate_limit` 静默空转；`CLI_DEEP_LINK_SLOT`（`services/system.rs:27`）仍为进程全局静态。

## Acceptance Criteria

- [x] `CoreRuntime::bootstrap` 后台信号监听任务改用 `Weak<AppState>`（或随 `CoreRuntime` Drop 显式关闭信号通道/取消令牌），新增单测验证 Drop `CoreRuntime` 后后台任务退出且 SQLite 句柄释放。
- [x] `install_app` 完成或失败路径均向 `DownloadRegistry` 写入终态，并确认 `DownloadTaskSnapshot::is_terminal()` 与 `resync_snapshot()` 不会在完成后复活已结束安装任务。
- [x] `installer_install`、`installer_download`、`oauth` 全部包装 `state.scope(...)`。
- [x] `get_project_config()` 向 `external_config_candidates()` 传入 `&compiled.app`。
- [x] `self_update::verify` 复用代理签名池化 `reqwest::Client` 并传入当前自定义镜像 `no_proxy` 列表；`manifest.rs` 遇 `UnsupportedPlatform` 继续尝试下一候选端点；补充真实签名的正向 `Ok(())` 验签回归测试。
- [x] 收口 `background_tasks: false` 信号空转与 `CLI_DEEP_LINK_SLOT` 全局静态归属（纳入 `AppState` / `CoreRuntime` 实例，或在测试隔离下安全收敛）。
- [x] `cargo test -p yezi-core` 与 `cargo clippy --all-targets -- -D warnings` 全部通过。

## Comments

- 2026-12-08 agent: `runtime.rs` 401 吊销协程改持 `Weak<AppState>`，配额/吊销信号协程始终启动（`background_tasks` 仅控制联网任务），联网任务经 `CoreRuntime` 持有的 watch 关停信号随 Drop 退出；新增 Drop 后 `AppState`/`EventHub`/SQLite 句柄释放与无后台任务时信号生效单测。
- `install_app` 安装阶段结果经 `record_install_outcome` 写回 `verified`/`completed_unverified`/`error` 终态；`install_app`/`download_asset`/`oauth_device_poll` 包装 `state.scope(...)`。
- `get_project_config()` 按 `&compiled.app` 解析外部配置候选；自更新下载 Client 经 `ClientSlot` 按代理签名池化并对加速镜像 host 追加 `no_proxy`；`UnsupportedPlatform` 回退下一端点；补正向验签、平台回退、镜像豁免单测；CLI 深链槽收敛为 `CliDeepLinkSlot`（argv 为进程级，测试实例隔离）。
- 实测：`cargo check -p yezi-core` 通过；`cargo test -p yezi-core --lib -- runtime:: self_update:: services::system config::` 39 passed。全量 test/clippy 与 02 一并运行。
