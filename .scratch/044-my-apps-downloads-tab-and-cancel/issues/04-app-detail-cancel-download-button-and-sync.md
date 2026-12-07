# Issue 04: 「应用详情」弹窗接入全局下载态并新增「取消下载」按钮

Status: resolved
Blocked by: 02

## Summary

让 `AppDetailModal` 与 `InstallActions` 接入全局 `downloadTasks` 状态（替代易丢失的组件内局部下载进度），并在下载进行中（覆盖「安装 / 更新」的下载阶段与「应用内仅下载」通道）新增显式「取消下载」按钮。

## Scope

- Allowed to modify:
  - `src/components/AppDetailModal/index.tsx`
  - `src/components/AppDetailModal/InstallActions.tsx`
  - `src/App.tsx`
  - `src/components/AppDetailModal/` 相关测试文件（如 `AppDetailModal.switch.test.tsx`、`AppDetailModal.i18n.test.tsx` 等）
- Do not modify:
  - `src-tauri/*`
  - `src/views/InstalledView.tsx`

## Implementation Details

1. **属性打通（`src/App.tsx` → `AppDetailModal` → `InstallActions`）**
   - `AppDetailModalProps` 新增可选属性：
     - `activeDownloadTask?: DownloadTaskItem | null`
     - `onDownloadAsset?: (id: string, assetName?: string) => Promise<DownloadAssetResult | undefined>`
     - `onCancelDownload?: (id: string) => Promise<void> | void`
   - `App.tsx` 渲染 `AppDetailModal` 时，从全局 `downloadTasks` 匹配 `normalizeId(selectedApp.id)` 透传 `activeDownloadTask`，并传入 `myApps.handleDownloadAsset` 与 `myApps.handleCancelDownload`（同时保持对无全局注入的独立单测兼容回退）。

2. **弹窗生命周期与进度同步（`src/components/AppDetailModal/index.tsx`）**
   - 移除 `AppDetailModal` 内部重复的 `tauriApi.onDownloadProgress` 订阅（或仅当未传入全局 `activeDownloadTask` / `onDownloadAsset` 时兜底使用本地 state，保证现有单测不破坏）。
   - 由 `activeDownloadTask` 派生：
     - 实时 `downloadProgress` 视图模型（`downloading` / `installing` / `verified` / `completed_unverified` / `cancelled` / `error` / `tampered`）；
     - `effectiveIsInstalling`：含 `activeDownloadTask?.status === 'downloading' || activeDownloadTask?.status === 'installing'`（当 `mode !== 'download_only'`）；
     - `isDownloadingOnly`：`activeDownloadTask?.mode === 'download_only' && activeDownloadTask?.status === 'downloading'`；
     - `downloadedFile`：优先读取 `activeDownloadTask?.mode === 'download_only' && activeDownloadTask?.status === 'completed'` 时的路径（若用户切换了 `selectedAssetName` 且与已完成任务 `assetName` 不一致，则隐藏「打开所在文件夹」以避免指向旧包）。
   - **关键体验**：关闭详情弹窗再重新打开同一应用时，`useEffect([app.id])` 仅重置 `showAllAssets`、`selectedAssetName`、`installError` 等视图局部 UI 态，**不再清掉正在后台进行的全局下载进度条与取消按钮**。

3. **「取消下载」按钮渲染与边界（`src/components/AppDetailModal/InstallActions.tsx`）**
   - 当 `canCancelDownload` 为真（即当前存在在途下载且 `status === 'downloading'`，未进入 `'installing'` 安装阶段）时，在 `.install-action-buttons` 中、紧邻主操作按钮（「正在安装...」或「正在下载...」）左侧渲染「取消下载」按钮：
     ```tsx
     <button
       type="button"
       className="btn-fluent btn-secondary"
       onClick={() => onCancelDownload(app.id)}
       disabled={isCancellingDownload}
       title={t('detail.install.cancel_download_title')}
     >
       {isCancellingDownload ? t('detail.install.cancelling_download') : t('detail.install.cancel_download')}
     </button>
     ```
   - 无论当前处于**原生安装包安装/更新**还是**非本平台产物的应用内仅下载**，`canCancelDownload` 逻辑统一生效。
   - 当状态切换到 `installing`（已拉起安装器或解压便携版）时，隐藏「取消下载」按钮，进度区文案显示「正在安装...」。
   - 用户点击「取消下载」并完成后，进度区短暂停留或复位，主按钮恢复为可点击的「安装」/「下载」，不阻塞切换其他资产或重新下载。

## Acceptance Criteria

- [ ] 应用详情单测新增并验证：
  - 下载进行中（`install` 模式与 `download_only` 模式各自一条用例）均在 `InstallActions` 渲染「取消下载」按钮，点击触发 `onCancelDownload(app.id)`；
  - `isCancellingDownload = true` 时按钮置灰显示「正在取消...」，不可重复点击；
  - 状态为 `installing` 时不渲染「取消下载」按钮；
  - 重开详情弹窗（或传入已存在进行中的 `activeDownloadTask`）直接展示当前进度条、`MB/s` 速率与「取消下载」按钮。
- [ ] `npx tsc --noEmit` 通过。
