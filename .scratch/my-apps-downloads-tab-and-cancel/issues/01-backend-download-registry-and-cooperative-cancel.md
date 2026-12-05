# Issue 01: 后端下载任务注册表、协同取消通道与安装阶段事件

Status: resolved
Blocked by: —

## Summary

在 Rust 后端建立按规范 `app_id` 索引的在途下载任务注册表与基于 `tokio::sync::watch` 的协同取消通道：
1. 在 `AppState` 新增活跃下载注册表，并提供 `cancel_download` Tauri 命令；
2. 让 `downloader_http`（HTTP 建连）与 `downloader_progress`（流式落盘）实时响应取消信号，立即删除 `.tmp` 临时文件、发射 `state = "cancelled"` 进度事件，并阻止 `download_asset_with_fallback_using` 误触公共镜像重试；
3. 在 `install_app` 进入原生安装器/便携解压前发射 `state = "installing"` 并注销可取消句柄；移除误杀慢速大包的整包 `reqwest` 请求总超时（保留连接超时与分片空闲超时）。

## Scope

- Allowed to modify:
  - `src-tauri/src/lib.rs`
  - `src-tauri/src/models.rs`
  - `src-tauri/src/installer/mod.rs`
  - `src-tauri/src/installer/downloader_http.rs`
  - `src-tauri/src/installer/downloader_progress.rs`
  - `src-tauri/src/commands/installer_download.rs`
  - `src-tauri/src/commands/installer_install.rs`
  - `src-tauri/src/commands/mod.rs`
  - `src-tauri/config.toml`（若需同步更新注释说明）
- Do not modify:
  - `src/*`

## Implementation Details

1. **活跃下载注册表（`src-tauri/src/installer/mod.rs` 或 `downloader_http.rs` + `src-tauri/src/lib.rs`）**
   - 定义轻量线程安全结构 `DownloadRegistry`（挂入 `AppState`）：
     - 内部以 `Mutex<DownloadRegistryInner>` 持有 `seq: u64` 与 `tasks: HashMap<String, (u64, tokio::sync::watch::Sender<bool>)>`（key 为 `canonical_app_id` 小写串）。
     - `register(&self, app_id: &str) -> (DownloadGuard<'_>, watch::Receiver<bool>)`：分配新 `seq`，覆盖或插入 `(seq, tx)`，返回 RAII `DownloadGuard`（`Drop` 时仅当 map 中仍是同一 `seq` 才移除，防快速取消后立即重下的 ABA 竞态）。
     - `cancel(&self, app_id: &str) -> bool`：查找对应 `tx`，调用 `let _ = tx.send(true)` 并返回 `true`；不存在则返回 `false`。
   - 为 `AppState` 新增 `pub downloads: crate::installer::DownloadRegistry`（所有测试内构造 `AppState` 的桩同步补全 `Default::default()`）。

2. **协同取消信号透传（`downloader_progress.rs` & `downloader_http.rs`）**
   - 在 `PersistError<E>` 新增 `Cancelled { downloaded: u64 }` 变体。
   - 为 `persist_stream_to_file` 新增带取消信号的核心函数（或扩展可选参数 `cancel_rx: Option<&mut watch::Receiver<bool>>`，保留原函数签名薄转发以兼容现有单测）：
     - 在每个 chunk 循环前先检查 `*rx.borrow()`，再用 `tokio::select!` 同时等待 `tokio::time::timeout(chunk_timeout, stream.next())` 与 `wait_cancelled(rx)`；
     - 一旦触发取消，立即删除 `tmp_path` 并返回 `Err(PersistError::Cancelled { downloaded })`。
   - 在 `downloader_http.rs` 新增支持取消信号的核心函数 `download_with_progress_cancellable`（现有 `download_with_progress` 可透传 `None` 保持兼容）：
     - 建连阶段 `client.get(download_url).send()` 用 `tokio::select!` 监听取消信号；
     - 响应流落盘阶段透传 `cancel_rx`；命中 `PersistError::Cancelled` 时清理 `TempFileGuard`、发射 `state = "cancelled"` 进度事件、记录 `[download] cancelled` 宽事件，并返回带常量前缀 `DOWNLOAD_CANCELLED_MARKER`（如 `"download-cancelled: 下载已取消"`）的错误。
   - **大文件慢速防误杀（已确认）**：移除 `build_download_client` 中的 `.timeout(Duration::from_secs(net_conf.download_timeout_seconds))`——`reqwest` 的 `.timeout` 作用于整次请求总时长（会在持续传输时误杀慢速大文件），改为仅保留 `connect_timeout(net_conf.connect_timeout_seconds)` 与 `persist_stream_to_file` 中的分片空闲超时 `chunk_timeout_seconds`；`src-tauri/src/config/schema.rs` 保留 `download_timeout_seconds` 字段以兼容既有外部 `config.toml`（可在 `src-tauri/config.toml` 更新注释说明）。

3. **禁止取消后误触镜像回退 & 安装阶段切换（`installer_download.rs` & `installer_install.rs`）**
   - 在 `download_asset_with_fallback_using` 失败分支中：若 `e.starts_with(DOWNLOAD_CANCELLED_MARKER)`，直接 `return Err(e)`，绝不进入 `wrap_gh_proxy_resolved` 重试。
   - 在 `download_asset_with_fallback` 内通过 `state.downloads.register(app_id)` 获取 `(guard, mut cancel_rx)`，在下载完成（或出错）后显式 `drop(guard)`。
   - 在 `install_app`（`src-tauri/src/commands/installer_install.rs`）调用 `execute_installation_with_name` 前，发射 `DownloadProgressPayload::emit_event(&app_handle, &app_id, ..., "installing", Some("正在安装..."))`（确保进度条与前端状态切换为不可取消的安装态）。
   - `DownloadProgressPayload`（`src-tauri/src/models.rs`）可选增加 `#[serde(default, skip_serializing_if = "Option::is_none")] pub file_name: Option<String>`（或保留现有字段由调用方补充）。

4. **新增命令 `cancel_download`**
   - 在 `src-tauri/src/commands/installer_download.rs` 定义：
     ```rust
     #[tauri::command(rename_all = "camelCase")]
     pub fn cancel_download(state: State<'_, AppState>, app_id: String) -> crate::AppResult<bool>
     ```
   - 经 `require_app_id(&app_id)` 归一化后调用 `state.downloads.cancel(&app_id)`。
   - 在 `src-tauri/src/lib.rs` 的 `tauri::generate_handler!` 中注册 `commands::cancel_download`。

## Acceptance Criteria

- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` 全部通过，且新增单元测试覆盖：
  - 下载进行中触发 `cancel_rx` 立即中断流、删除 `.tmp` 文件并返回 `DOWNLOAD_CANCELLED_MARKER`；
  - `download_asset_with_fallback_using` 收到取消错误时**不会**触发 `gh-proxy` fallback 二次请求；
  - `DownloadRegistry` 的 ABA 保护：旧任务 `Drop` 不得移除同名 `app_id` 新任务的取消句柄；
  - `cancel_download` 对不存在/已完成的 `app_id` 返回 `false`，对进行中任务返回 `true`；
  - `build_download_client` 不再设置整包 `.timeout(...)`（总耗时超过原阈值但持续稳定出块的流不会中断）。
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets` 无新增告警。
