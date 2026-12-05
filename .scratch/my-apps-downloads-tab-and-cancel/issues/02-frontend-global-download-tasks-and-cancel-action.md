# Issue 02: 前端全局下载任务状态、仅下载收口与取消动作

Status: resolved
Blocked by: 01

## Summary

将原本分散在 `AppDetailModal` 组件内部的下载进度监听与「应用内仅下载」流程提升至应用级状态域（`useInstallState` / `useMyAppsState`），并打通 `cancelDownload` IPC 动作，使「我的应用」和「应用详情」共享同一份实时的下载任务列表。

## Scope

- Allowed to modify:
  - `src/types/index.ts`
  - `src/services/api.ts`
  - `src/services/api/installer.ts`
  - `src/app/hooks/useInstallState.ts`
  - `src/app/hooks/useMyAppsState.ts`
  - `src/app/AppContext.tsx`（若需经 context 暴露任务或取消回调）
  - `src/App.tsx`
  - `src/app/hooks/useInstallState.test.tsx`
  - `src/app/hooks/useMyAppsState.test.tsx`
- Do not modify:
  - `src-tauri/*`
  - `src/views/InstalledView.tsx`
  - `src/components/AppDetailModal/*`

## Implementation Details

1. **类型与 API 契约（`src/types/index.ts`、`src/services/api.ts`、`src/services/api/installer.ts`）**
   - `DownloadProgressPayload['state']` 补充 `'cancelled'`，可选补充 `file_name?: string`。
   - 定义 `DownloadTaskItem` 类型（涵盖 `appId`、`rawAppId`、`appName`、`icon?`、`iconBg?`、`assetName`、`mode: 'install' | 'update' | 'download_only'`、`status: 'downloading' | 'installing' | 'completed' | 'cancelled' | 'error'`、`downloadedBytes`、`totalBytes`、`speedBytesPerSec`、`message?`、`isCancelling?: boolean`、`filePath?`、`startedAt`、`finishedAt?`）。
   - `ViewFocus` 可扩展支持 `'updates' | 'downloads'`（如需要从提示跳转「下载」分页）。
   - 定义 `DOWNLOAD_CANCELLED_MARKER = 'download-cancelled:'`；
   - `CMD` 新增 `cancelDownload: 'cancel_download'`，`installerApi.cancelDownload(appId: string)` 调用 `tauriInvoke<boolean>(CMD.cancelDownload, { appId })`（严格 camelCase），并挂入 `tauriApi.cancelDownload`。

2. **全局进度订阅与仅下载收口（`src/app/hooks/useInstallState.ts`）**
   - 在 `useInstallState` 内部维护 `downloadTasks: DownloadTaskItem[]`（或 `ReadonlyMap<string, DownloadTaskItem>` / 按时间倒序列表）及唯一的 `tauriApi.onDownloadProgress` 订阅：
     - 收到 `downloading`：更新对应 `appId` 任务的 `downloadedBytes`、`totalBytes`、`speedBytesPerSec`、`message`、`status = 'downloading'`（若无元数据兜底用 `apps` 索引补全 `appName`/`icon`/`iconBg`）。
     - 收到 `installing`：切换 `status = 'installing'`、`isCancelling = false`。
     - 收到 `cancelled`：更新为 `status = 'cancelled'`、`isCancelling = false`。
     - 收到 `error` / `tampered`：更新为 `status = 'error'`、`message`、`isCancelling = false`。
     - 收到 `verified` / `completed_unverified`：若任务是 `'download_only'` 保留 `completed` 状态等待返回值写入 `filePath`；若处于安装链路则等待 `installApp` 完成（或随后收到 `installing`）。
   - 新增 `handleDownloadAsset(id: string, assetName?: string): Promise<DownloadAssetResult | undefined>`：
     - 复用 `installingRef` 互斥锁（防止同一应用同时发起安装和仅下载），写入任务 `mode: 'download_only'`，完成后更新 `status = 'completed'` 与 `filePath`（方便在「下载」分页和「应用详情」都能一键打开文件夹）。
   - `handleInstallApp` / `handleUpdateApp` / `handleBatchInstallApp` / `handleBatchUpdateApp` 发起时预登记 `DownloadTaskItem`（传入从 `apps` / `installedApps` 解析的 `appName`、`assetName`、`icon`、`iconBg`）：
     - 若任务最终成功安装：默认从 `downloadTasks` 自动移除（已进入「全部」已安装列表），并清理错误态；
     - 若命中 `UNVERIFIED_ASSET_MARKER` 待确认弹窗：移除占位任务避免卡在「下载中」；
     - 若命中 `DOWNLOAD_CANCELLED_MARKER`（或含取消错误）：标记任务为 `cancelled`、弹出温和 `info` Toast（不弹 `error` Toast），**对调用方按取消收口且允许再次重试**；
     - 其它异常：更新任务 `status = 'error'` 与 `message`。

3. **取消与清理动作（`useInstallState.ts` & `useMyAppsState.ts`）**
   - `handleCancelDownload(id: string): Promise<void>`：
     - 若任务当前不是 `'downloading'` 或已处于 `isCancelling`，直接返回；
     - 立即将任务置为 `isCancelling: true`，调用 `await tauriApi.cancelDownload(id)`；
     - 若返回 `false`（例如恰好已推进到安装阶段或已结束），复位 `isCancelling: false`。
   - `handleDismissDownloadTask(id: string)` & `handleClearFinishedDownloads()`：移除单条或批量清空非进行中（`completed` / `cancelled` / `error`）的记录。
   - `handleRetryDownloadTask(task: DownloadTaskItem)`：按 `task.mode`（`install` / `update` / `download_only`）与 `task.assetName` 重新发起对应动作。
   - 通过 `useMyAppsState` 和 `App.tsx` 将 `downloadTasks`、`handleDownloadAsset`、`handleCancelDownload`、`handleDismissDownloadTask`、`handleClearFinishedDownloads`、`handleRetryDownloadTask` 透出给 `InstalledView` 与 `AppDetailModal`。

## Acceptance Criteria

- [ ] `useInstallState.test.tsx` 与 `useMyAppsState.test.tsx` 覆盖并验证：
  - `yezi://download-progress` 事件正确更新 `downloadTasks` 的 `downloading` → `installing` → 安装完成移除；
  - `download_only` 完成后保留 `completed` 与 `filePath`；
  - 调用 `handleCancelDownload` 会发送 `cancelDownload({ appId })` 并将任务标记为 `isCancelling`，后端返回取消标记后弹出 `info` Toast 并释放 `installingRef` 锁以允许立即重试；
  - 命中 `UNVERIFIED_ASSET_MARKER` 时不会在 `downloadTasks` 残留假“下载中”条目。
- [ ] `npx tsc --noEmit` 通过。
