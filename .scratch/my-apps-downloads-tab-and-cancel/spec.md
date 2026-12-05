# Feature Spec: 「我的应用」下载分页与「应用详情」取消下载

> 状态：Implemented
> 关联契约：`CONTEXT.md`（我的应用、应用详情、应用内仅下载、规范应用标识、SHA-256 完整性校验）、`docs/count-display.md`（数量显示规范）、ADR-0001、ADR-0004、ADR-0010、ADR-0022

---

## 1. 背景与现状缺口

当前下载/安装链路存在三处直接影响可用性的缺口：

1. **下载态局部化，跨页面不可见且易丢失**
   - `downloadProgress`、`isDownloadingOnly`、`isInstalling` 仅存放在 `src/components/AppDetailModal/index.tsx` 组件局部 state 中；关闭「应用详情」弹窗再重新打开会丢失进度条和文件信息；
   - 「我的应用」（`InstalledView`）目前仅包含 `全部 / 有更新 / 已锁定` 三个筛选签，无法集中查看当前正在下载/安装的应用任务，也无法从「我的应用」直接管理在途下载。
2. **缺少主动取消下载能力**
   - `src-tauri/src/installer/downloader_http.rs` 与 `downloader_progress.rs` 没有协同取消通道；一旦镜像节点或上游速率跌至 `0.1 MB/s`，用户无法在「应用详情」或「我的应用」中中止下载，只能被动等待超时或关闭进程；
   - `src-tauri/config.toml` 的 `download_timeout_seconds = 300` 直接作为 `reqwest::ClientBuilder::timeout`（整包总超时），慢速大包（如 160MB+ 安装包）会在有流量传输的情况下于第 300 秒被强行切断，而实际防卡死已由 `chunk_timeout_seconds = 30` 承担。
3. **下载与安装阶段缺少明确事件边界**
   - `DownloadProgressPayload.state` 虽在 `src/types/index.ts` 预留了 `'installing'`，但 `src-tauri/src/commands/installer_install.rs` 进入 `execute_installation_with_name` 前未发射该事件，前端无法准确区分“网络下载中（可取消）”与“原生安装器执行/便携解压中（不可取消）”。

---

## 2. 产品与架构决策

1. **协同取消仅作用于网络下载阶段，且严禁触发镜像回退重试**
   - 后端在 `AppState` 维护按规范应用标识（小写 `app_id`）索引的活跃下载注册表 `active_downloads`（带单调递增 `task_seq: u64` 防止快速取消再重下的 ABA 竞态）。
   - `downloader_http` / `downloader_progress` 在 HTTP 建连与流式落盘循环中通过 `tokio::select!` 监听 `watch::Receiver<bool>`；收到取消后立即关闭并删除 `.tmp` 临时文件，发射 `state = "cancelled"` 进度事件，返回带机器可读前缀 `download-cancelled:` 的错误。
   - `download_asset_with_fallback_using` 遇到取消错误时直接透传，**绝不**再触发直连失败换公共镜像（`gh-proxy`）的自动重试。
   - 进入 `execute_installation_with_name` 前后端发射 `state = "installing"` 并注销 `active_downloads`，前端据此隐藏/禁用「取消下载」按钮。

2. **全局提升下载任务状态（单一事件订阅源）**
   - 在 `useInstallState`（并入 `useMyAppsState` 对外透出，经 `AppContext` / props 下发）维护全局 `downloadTasks`（`Map<string, DownloadTaskItem>`）与唯一的 `yezi://download-progress` 订阅；
   - 同时将「应用内仅下载」（`downloadAsset`）纳入 `useInstallState`（`handleDownloadAsset`），与「安装 / 更新」（`installApp`）共用并发互斥锁（`installingRef`）、任务列表与 `handleCancelDownload(appId)`；
   - `AppDetailModal` 改为消费全局 `downloadTasks` 对应条目，实现「我的应用 → 下载」分页与「应用详情」弹窗之间的毫秒级状态同步。

3. **「我的应用」新增第 4 个筛选签：`下载`**
   - 扩展 `InstalledFilterTabId` 为 `'all' | 'updatable' | 'frozen' | 'downloads'`。
   - 已确认保留策略（兼顾会话内可追溯性与 `docs/count-display.md` 严格同源约束）：
     - 「下载」分页展示当前会话的下载任务：进行中（`downloading` / `installing`）置顶，已结束（仅下载完成 / 已取消 / 失败）保留在下方便于「打开所在文件夹」或「重试」，并提供「清空已结束」按钮；
     - Tab 上的 `<CountBadge>` 严格等于切到「下载」分页后（受页内搜索框过滤）的可见行数，零值时显示 `0`（与 `已锁定 0` 一致）；
     - 安装/更新成功并入「全部」列表后自动从「下载」列表移除并弹出成功 Toast（仅「应用内仅下载」完成、取消、失败条目保留至用户清除或重试，亦可点击「重试」/「移除」）。
     - `ManageFilterBar` 渲染条件放宽为 `installedApps.length > 0 || isPlatformFilteredEmpty || downloadTasks.length > 0`，避免未装任何应用时看不到「下载」分页。
     - 侧栏「我的应用」导航角标仍仅统计 `updatableInstalledCount`（可更新数），不把下载任务数混入更新角标。

4. **移除整包下载总超时截断（已确认）**
   - 移除 `downloader_http::build_download_client` 中作用于整个 HTTP 生命周期的 `.timeout(net_conf.download_timeout_seconds)`，仅保留 `connect_timeout_seconds`（15s 建连超时）与流式读取阶段的 `chunk_timeout_seconds`（30s 分片空闲断流保护）；
   - `src-tauri/config.toml` 与 `src-tauri/src/config/schema.rs` 保留 `download_timeout_seconds` 字段以兼容既有外部配置文件（并同步更新注释说明），配合显式「取消下载」按钮把中断控制权交给用户。

---

## 3. 核心数据契约

### 3.1 后端 → 前端事件载荷 (`DownloadProgressPayload`)

`src-tauri/src/models.rs` 与 `src/types/index.ts`：
- `state` 合法枚举扩展为：`'downloading' | 'verified' | 'completed_unverified' | 'installing' | 'cancelled' | 'error' | 'tampered'`
- 可选扩展字段：`file_name?: string`（`#[serde(default, skip_serializing_if = "Option::is_none")]`），便于跨页面在无 `AppDetail` 上下文时直接展示产物文件名。

### 3.2 新增 IPC 命令 (`cancel_download`)

- Rust（`src-tauri/src/commands/installer_download.rs`，经 `commands/mod.rs` 导出并在 `lib.rs` 注册）：
  ```rust
  #[tauri::command(rename_all = "camelCase")]
  pub fn cancel_download(state: State<'_, AppState>, app_id: String) -> crate::AppResult<bool>
  ```
- 前端（`src/services/api.ts` + `src/services/api/installer.ts`）：
  - `CMD.cancelDownload = 'cancel_download'`
  - `cancelDownload(appId: string): Promise<boolean>` → `tauriInvoke<boolean>(CMD.cancelDownload, { appId })`
- Demo Mock（`src/demo/handlers/installer.ts` + `src/demo/tauri-mock.ts`）：
  - 仅读取 `argStr(args, 'appId')`（严禁 snake_case 回退），中断模拟进度循环并发出 `state: 'cancelled'`。

---

## 4. 工单拆解与执行顺序

| 编号 | 工单 | 依赖 | 状态 |
| --- | --- | --- | --- |
| `01` | [后端下载任务注册表、协同取消通道与安装阶段事件](./issues/01-backend-download-registry-and-cooperative-cancel.md) | — | `ready-for-agent` |
| `02` | [前端全局下载任务状态、仅下载收口与取消动作](./issues/02-frontend-global-download-tasks-and-cancel-action.md) | `01` | `ready-for-agent` |
| `03` | [「我的应用」新增「下载」分页与数量角标对齐](./issues/03-my-apps-downloads-tab-ui-and-counts.md) | `02` | `ready-for-agent` |
| `04` | [「应用详情」弹窗接入全局下载态并新增「取消下载」按钮](./issues/04-app-detail-cancel-download-button-and-sync.md) | `02` | `ready-for-agent` |
| `05` | [Demo Mock、国际化文案与全量门禁回归验证](./issues/05-demo-i18n-and-regression-gates.md) | `03`, `04` | `ready-for-agent` |

---

## 5. 已确认决策记录

- **「下载」分页保留口径（已确认）**：展示进行中任务（`downloading` / `installing`）及本次会话已结束记录（仅下载 `completed`、`cancelled`、`error`），并提供「清空已结束」按钮；安装/更新成功并入「全部」列表后自动移出「下载」分页。
- **整包下载超时策略（已确认）**：在 `downloader_http::build_download_client` 中正式移除作用于整次请求生命周期的 `.timeout(download_timeout_seconds)`，仅保留 `connect_timeout_seconds` 与流式分片 `chunk_timeout_seconds` 空闲检测，避免慢速大包在持续传输中被 300s 总超时误杀。
