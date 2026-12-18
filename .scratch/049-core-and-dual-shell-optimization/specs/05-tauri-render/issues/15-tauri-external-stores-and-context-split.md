# Issue 15 · 解耦 `App.tsx` 高频流式状态、拆分 `AppContext` 与搜索防抖

Status: ready-for-agent
Blocked by: 01, 02

[S05 · Tauri 订阅、图标与首屏](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [01](../../01-core-entry/issues/01-facade-and-tauri-io.md)（S01）、[02](../../01-core-entry/issues/02-event-stream-and-resync.md)（S01）。直接后续为 [16](16-tauri-icon-store-o1-and-viewport-gate.md)、[17](17-tauri-markdown-inplace-and-list-hotpaths.md)、[18](18-tauri-code-splitting-and-css-perf.md)、[22](../../07-shared-capabilities/issues/22-startup-and-platform-batch.md)（S07）、[25](../../07-shared-capabilities/issues/25-stable-self-update.md)（S07）、[30](../../09-performance-evaluation/issues/30-event-and-catalog-evaluation.md)（S09）。

## 目标与复现输入

1. `useDownloadTasks.ts`（200ms 一次 `DownloadProgress`）与 `useUpdatesState.ts`（流式 `update-check-progress`）仍用 React `useState` 挂载在 `App.tsx`，虽然已有 `CardTaskStatus.tsx` 外部 Store，但 `App.tsx` 整棵树（含 `TitleBar`、`Sidebar`、`useAppSelectors`、当前视图与 `AppDetailModal`）仍每 200ms 全量重渲染。
2. `useAppSubscriptions.ts:174-183` → `useCatalogLists.ts:58-79` 每收到一条 `yezi://icon-ready` 就调用 `patchAllLists` 改写 5 个 React 目录数组，反复重算 `selectMergedCatalogApps`、`appsById`、`platformCounts`、`allowedIds`。
3. `TitleBar.tsx:99-115` 每次按键同步调用 `onSearchDraft(val)` → `useSearchState.ts:173-190` 立刻更新 `App.tsx` 的 `searchQuery`，完全抵消 250ms 防抖。
4. `AppContext.tsx:63-81` 将 10 个易变字段与稳定 Action 混在单个 Context 对象中，任何状态变动导致全部消费者重渲染；5 个视图各自重建 `appsById` 而不共享。

## 生产入口

- `apps/tauri/src/App.tsx:71-437`
- `apps/tauri/src/app/AppContext.tsx:1-95`
- `apps/tauri/src/app/CardTaskStatus.tsx:32-62`
- `apps/tauri/src/app/hooks/{useDownloadTasks.ts:35-307,useUpdatesState.ts:67-121,useCatalogLists.ts:58-79,useSearchState.ts:173-190}`
- `apps/tauri/src/components/TitleBar.tsx:99-115`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 新增模块级外部 Store `services/downloadTasksStore.ts` 与 `services/updateProgressStore.ts`（参考 `CardTaskStatus.tsx` 与 `cardInstallActions.ts` 的 `useSyncExternalStore` 模式），暴露细粒度 Hook（如 `useDownloadTasks()`、`useDownloadTask(appId)`、`useUpdateCheckProgress()`）；仅在 `DownloadTaskRow`、更新进度条、`AppDetailModal` 安装操作区订阅，彻底将高频 tick 移出 `App.tsx`。
2. 移除 `useCatalogLists.ts` 收到 `icon-ready` 后对 5 个 `AppSummary[]` 数组的 `patchIcons` 写回（`<AppIcon>` 独立订阅 `iconStore`）；保留目录首次加载与显式同步时的元数据刷新。
3. 将 `AppContext` 拆分为 `AppActionsContext`（引用稳定）与细粒度状态 Context，并透出 `appsById: ReadonlyMap<string, AppSummary>`；稳定 `useMyAppsState`、`useInstallState`、`useUpdatesState`、`useCustomApps`、`usePlatformFilter`、`useAppSettings` 返回对象与 `App.tsx` 传入回调，并为 `Sidebar`、`TitleBar`、`ShelfCard`、`LaunchpadCard`、`ReadmeSection` 施加 `React.memo`。
4. 将搜索输入框草稿状态保留在 `TitleBar` 本地，防抖触发或提交时再通过 `React.startTransition` 更新 `searchQuery`（首次输入变脏时用 ref 标记只清一次旧在线态）。

## 实施验收清单

- [ ] 组件渲染计数单测验证：连续推送 10 次 `yezi://download-progress` 与 `yezi://update-check-progress` 时，`App`、`Sidebar` 与目录列表 `AppCard` 重渲染次数均为 **0**，仅目标进度组件更新。
- [ ] 单测验证：连续到达 20 条 `yezi://icon-ready` 时，不触发 `useAppSelectors` 重算与目录数组引用变化，而对应 `<AppIcon>` 正常展示图标。
- [ ] 单测验证：在 `TitleBar` 连续键入 5 个字符（防抖窗口内）不触发 `App` 级别 `searchQuery` 重渲染，防抖到期后正确触发本地与在线搜索。
- [ ] `pnpm --dir apps/tauri check` 全绿（含所有 `App.*.test.tsx` 与 `noDirectInvoke.test.ts`）。

## 边界与交付

不改变下载/更新/搜索对外交互语义及 Tauri 事件契约；Demo 模式同步兼容。

## Comments
