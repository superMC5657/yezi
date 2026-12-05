# Issue 03: 「我的应用」新增「下载」分页与数量角标对齐

Status: resolved
Blocked by: 02

## Summary

在「我的应用」（`InstalledView`）的筛选标签栏中新增第 4 个分页「下载」（`downloads`），展示当前进行中及本次会话已结束（仅下载完成 / 已取消 / 失败）的下载任务，实时渲染下载进度、速度、取消下载、重试与打开文件夹等操作，并严格遵守 `docs/count-display.md` 的数量角标规范。

## Scope

- Allowed to modify:
  - `src/views/manage/manageModel.ts`
  - `src/views/InstalledView.tsx`
  - `src/views/InstalledView/DownloadTaskRow.tsx`（新建子组件，保持 `InstalledView.tsx` 精简）
  - `src/styles/` 中管理列表行 / 下载进度条样式（如有需要）
  - `src/views/InstalledView.test.tsx`
  - `src/views/manage/manageModel.test.ts`（或现有单测文件）
  - `src/App.tsx`（透传新增属性/回调，若 `myApps` 未覆盖独立渲染路径）
- Do not modify:
  - `src-tauri/*`
  - `src/components/AppDetailModal/*`

## Implementation Details

1. **模型扩展与筛选计数（`src/views/manage/manageModel.ts`）**
   - `export type InstalledFilterTabId = 'all' | 'updatable' | 'frozen' | 'downloads';`
   - 新增纯函数 `matchesDownloadTaskSearch(task: DownloadTaskItem, query: string): boolean`（匹配 `appName`、`assetName`、`rawAppId`、`appId`，大小写不敏感）。
   - 新增纯函数 `filterAndSortDownloadTasks(tasks: readonly DownloadTaskItem[], query: string): DownloadTaskItem[]`：
     - 进行中任务（`downloading` / `installing`）排在前面（按 `startedAt` 倒序），其余已结束任务（`error` / `cancelled` / `completed`）排在后面（按 `finishedAt ?? startedAt` 倒序）。

2. **标签栏与可见性门控（`src/views/InstalledView.tsx`）**
   - `filterTabs` 追加：
     `{ id: 'downloads', label: t('installed.filter_downloads'), count: visibleDownloadTasks.length }`
     - 角标使用 `ManageFilterBar` 内置 `<CountBadge value={tab.count} active={isActive} />`，零值时显示 `0`，随页内 `searchQuery` 实时变化（满足「tab 数字恒等于切到该签后的可见行数」）。
   - `ManageFilterBar` 渲染条件放宽为：
     `installedApps.length > 0 || isPlatformFilteredEmpty || downloadTasks.length > 0`
     - 确保 `installedApps.length === 0` 但存在下载任务时仍展示顶部筛选栏（且 `activeTab === 'downloads'` 时正常展示任务列表而非「暂未安装任何应用」空态）。
   - 切到 `activeTab === 'downloads'` 时：
     - 若存在已结束任务（`completed` / `cancelled` / `error`），在控制栏右侧（或列表顶部工具行）提供「清空已结束」按钮；
     - 隐藏不适用于下载任务的「按安装时间/名称排序」按钮（或保留通用布局，仅切签切换展示逻辑）。
     - 若 `visibleDownloadTasks.length === 0`：
       - `downloadTasks.length === 0` → 渲染空态（如 `installed.downloads_empty_title` / `installed.downloads_empty_desc`）；
       - `searchQuery.trim() !== ''` → 渲染未匹配搜索词空态并带重置按钮。

3. **下载任务行组件（`src/views/InstalledView/DownloadTaskRow.tsx`）**
   - 复用 `.installed-list-row.manage-row` 与 `AppIconFrame`、`rowClickHandler`（点击整行可打开 `AppDetailModal` 查看详情）：
   - **左侧信息**：
     - 应用名 + 模式徽标（`.manage-micro-tag`：`安装` / `更新` / `仅下载`）
     - 资产文件名（`task.assetName`）
     - 紧凑进度条 + 状态文本：
       - `downloading`：`已下载 / 总大小`（如 `18.4 MB / 161.9 MB`，`totalBytes === 0` 时仅显示已下载大小）+ 实时速度 `X.X MB/s`；若 `isCancelling` 则显示「正在取消...」
       - `installing`：「正在安装...」
       - `completed`：「下载完成，已保存」
       - `cancelled`：「已取消下载」
       - `error`：错误摘要（`task.message`）
   - **右侧操作（`data-row-click-ignore`）**：
     - `downloading`：渲染「取消下载」按钮（`isCancelling` 时 `disabled` 并显示「正在取消...」）
     - `installing`：禁用状态的「正在安装...」按钮（不可取消）
     - `completed`（仅下载）：「打开所在文件夹」按钮 + 「移除」图标按钮
     - `cancelled` / `error`：「重试」按钮 + 「移除」图标按钮

## Acceptance Criteria

- [ ] `InstalledView.test.tsx` 新增并验证：
  - 筛选签展示 `全部 / 有更新 / 已锁定 / 下载` 四个 tab，且各自 `<CountBadge>` 均在 0 值时正常显示并与搜索词过滤后的可见行数一致；
  - 即使 `installedApps = []`，只要 `downloadTasks` 非空仍展示 `ManageFilterBar`，切到「下载」签能看到任务行并实时渲染进度与速度；
  - 点击进行中任务的「取消下载」触发 `onCancelDownload(appId)`；`installing` 态不展示可点击的取消按钮；
  - 已完成（`download_only`）行支持「打开所在文件夹」，已取消/失败行支持「重试」与「移除」，工具栏支持「清空已结束」。
- [ ] `countDisplay.test.ts` 与 `npx tsc --noEmit` 通过。
