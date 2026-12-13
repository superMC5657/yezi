# Feature Spec (Group 1): 分支基线、`yezi-core` 提取与独立运行时

> 状态：Planned
> 隶属路线图：[`.scratch/gpui-migration/map.md`](../gpui-migration/map.md)
> 关联契约：`CONTEXT.md`（D1–D10）、ADR-0003（SQLite & ETag）、ADR-0004（流式下载与 SHA-256）、ADR-0006（多托管源）、ADR-0007/0009（清单同步）、ADR-0015（统一图标获取）、ADR-0025（动态系统代理与资产缓存）、ADR-0034（统一配置中枢）。
> **ADR 冲突声明**：_Contradicts ADR-0001 (Tauri 2 coupled backend runtime), worth reopening because a UI-free `yezi-core` lets GPUI call the domain in-process with zero JSON IPC; the `gpui` branch drops the Tauri shell entirely instead of keeping a transitional adapter._

---

## 1. 背景与现状审计（基于 `gpui-baseline`）

`src-tauri/src/` 业务模块化程度高（`db/`、`forge/`、`github/`、`installer/`、`launchpad/`、`icons/`、`oauth/`、`proxy/`、`repositories/`、`scanner/`、`trends/`、`userdata/`、`config/`），Tauri 耦合集中在：

1. **事件发射**：`lib.rs` 启动后台协程（4 个 `GLOBAL_*_TX` 静态 `OnceLock` 通道 + 启动清单同步）、`icons/fetch.rs` / `icons/lanes.rs`、`installer/downloader_http.rs` + `models.rs`（`DownloadProgressEvent::emit(&AppHandle)`）、`commands/updates_check.rs`（进度/完成事件为无类型 `serde_json::json!`）、`github/affinity/sync.rs`（`tauri::async_runtime::spawn`）。共 **10** 个 `yezi://*` 事件。
2. **命令层**：`commands/*.rs`（24 个文件，110 个注册命令）以 `tauri::State<'_, AppState>` / `AppHandle` 为入参，且 `catalog_search.rs`、`installer_install.rs`、`scanner.rs`、`updates_check.rs`、`history.rs`、`catalog_custom.rs` 含大量编排逻辑。
3. **日志**：`z_log.rs` 依赖 `tauri-plugin-log`、`AppHandle::path().app_log_dir()`，并含 WebView 日志转发（`resolve_webview_tag_and_body`）。
4. **窗口尺寸**：`window_size.rs` 纯数学与 `tauri::App` / `Window` 钩子混在同文件。
5. **自更新**：`tauri-plugin-updater`（配置在 `tauri.conf.json` `plugins.updater`）。
6. **原生对话框**：`rfd::FileDialog` 散落在 `commands/settings.rs`（`select_folder`）、`commands/history.rs`（备份导出）、`z_log.rs`（日志包导出）。

`github/markdown.rs`、`icons/probe.rs`、`scanner/matcher.rs` 中出现的 `tauri` 字样是数据（README 路径夹具、第三方仓图标探测、匹配停用词），不是耦合。

---

## 2. 目标架构

### 2.1 无过渡壳

`gpui` 分支不保留 `src-tauri` 适配器：Issue 01 一次性删除 Tauri 壳、React、Live Demo 与 Node 工具链，`yezi-core` 从第一天起零 Tauri 依赖；`main` 分支继续承担 Tauri 版发布。

### 2.2 强类型事件总线

`crates/yezi-core/src/events.rs`：

```rust
#[derive(Debug, Clone)]
pub enum CoreEvent {
    QuotaUpdated(HostQuotaEvent),
    WatchUpdated(WatchUpdatedPayload),
    OAuthExpired,
    AffinityUpdated,
    CatalogSynced,
    IconReady(IconReadyPayload),
    DownloadProgress(DownloadProgressEvent),
    UpdateCheckProgress(UpdateCheckProgress),   // { checked, total, app_id, app_name }
    UpdateItemFound(UpdateItem),
    UpdateCheckFinished(UpdateCheckFinished),   // { total_checked, total_found }
}
```

- `EventHub` 封装 `tokio::sync::broadcast::Sender<CoreEvent>`（容量 ≥ 512）；`broadcast` 在订阅者滞后时丢最旧消息，因此**终态不能只靠事件**：下载终态与更新检查结果必须可经快照接口（`DownloadRegistry::snapshot()`、`get_cached_updates`）重建，订阅者收到 `RecvError::Lagged` 时重拉快照。
- 不再使用进程级静态通道：`notify_auth_expired()` 等入口改为经 `CoreRuntime` 持有的 `EventHub` 发射，测试可并行创建多个隔离运行时。

### 2.3 `CoreRuntime` 与服务门面

- `CoreRuntime::bootstrap(BootstrapOptions)` 封装 `lib.rs::run()` 的 setup 序列（日志 → 数据目录 → 代理快照 → SQLite + strict_errors → 缓存清扫 → `CatalogService` / `MirrorManager` → 后台任务），数据目录按 `[app].channel` 与 `YEZI_DATA_DIR` 解析（见路线图 §3.3）。
- `crates/yezi-core/src/services/<domain>.rs` 暴露无 UI 类型的 async/sync 方法；UI 交互（文件对话框、剪贴板）不进 core，core 只收路径参数。

### 2.4 纯 Rust 自更新

`yezi_core::self_update`：双清单拉取（按 `[app].channel` 选择清单名）、`minisign-verify` 验签、流式下载、三平台安装交接。

---

## 3. Issue 拆分与依赖

```text
[01 分支基线、仓库瘦身与 yezi-core 机械迁移]
                │
                ▼
[02 CoreRuntime 启动编排与事件总线语义]
                │
       ┌────────┼────────┐
       ▼        ▼        ▼
[03 服务门面收敛]  [04 独立日志与窗口几何]  [05 纯 Rust 自更新]
```

1. [`01-cargo-workspace-and-yezi-core-skeleton.md`](./issues/01-cargo-workspace-and-yezi-core-skeleton.md)（`ready-for-agent`，`Blocked by: none`）
2. [`02-core-event-bus-and-app-runtime.md`](./issues/02-core-event-bus-and-app-runtime.md)（`ready-for-agent`，`Blocked by: 01`）
3. [`03-tauri-free-service-facade.md`](./issues/03-tauri-free-service-facade.md)（`ready-for-agent`，`Blocked by: 02`）
4. [`04-standalone-logging-and-window-geometry.md`](./issues/04-standalone-logging-and-window-geometry.md)（`ready-for-agent`，`Blocked by: 02`）
5. [`05-pure-rust-self-updater.md`](./issues/05-pure-rust-self-updater.md)（`ready-for-agent`，`Blocked by: 02`）

---

## 4. 整体验收标准

- `cargo tree -p yezi-core -e normal` 不含 `tauri*`、`wry`、`tao`、`rfd`、`gpui*`；
- 基线 `src-tauri` 的 Rust 测试全部迁入 `yezi-core` 并通过，`#[test]` 总数不少于基线（以 `rg -c "#\[(tokio::)?test\]"` 计）；
- `yezi-core` 在纯 Rust 测试进程中完成 `CoreRuntime::bootstrap`、全部服务调用、日志滚动脱敏、本地桩 HTTP 自更新验签全链路；
- `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全绿；仓库内无 `package.json` / `pnpm-lock.yaml` / `src/` / `src-tauri/`。
