# Issue 04 · 修复 Tauri 空平台筛选穿透与生产 IPC dev 守卫

Status: resolved
Blocked by: none

[S02 · 交互对齐、短超时与启动维护](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。没有直接后续。

## 目标与复现输入

1. 当用户在侧栏取消勾选全部设备平台（`selectedPlatforms.size === 0`）时，GPUI `platform_filter.rs:245-258` 先判断空选集并返回 `false`（展示空筛选态），而 Tauri `platformFilter.ts:76-83` 先判断 `isPlatformLoading(...)` 返回 `true`，导致仍在加载平台信息的未收录应用穿透空筛选继续显示。
2. `apps/tauri/src/services/api/client.ts:7-11` 以 `typeof process === 'undefined' || process.env?.NODE_ENV !== 'production'` 控制 camelCase 键名开发警告；在 Vite WebView 生产包中 `process` 未定义，导致该分支恒为 `true`，每次生产 IPC 调用都执行 `Object.keys(args)` 遍历。

## 生产入口

- `apps/tauri/src/lib/platformFilter.ts:76-83`
- `apps/gpui/src/stores/platform_filter.rs:245-258`（行为对照基线）
- `apps/tauri/src/services/api/client.ts:6-16`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 调整 `apps/tauri/src/lib/platformFilter.ts` 判定顺序：当 `selectedPlatforms.size === 0` 时立即返回 `false`，绝不因 `isPlatformLoading` 放行任何行；核对全站所有视图（目录、搜索、趋势、广场、收藏、我的应用）在空选择下均渲染空筛选态。
2. 将 `client.ts:7` 替换为 `if (import.meta.env.DEV)`，确保开发与测试环境保留非法 snake_case 键名报错，生产包由 esbuild 静态死代码消除（DCE）。

## 实施验收清单

- [x] 新增/更新 `platformFilter` 单测与 `App.platformFilter.test.tsx`：全取消平台且存在 `isPlatformLoading === true` 条目时，结果集为空，与 GPUI 行为完全一致。
- [x] `ipcArgsNaming.test.ts` 与 `client` 单测保持通过，开发态仍拦截 snake_case 键；执行 `pnpm --dir apps/tauri build` 确认产物中不包含 `[ipc-args]` 校验死代码。

## 边界与交付

仅修正筛选判定顺序与环境变量守卫，不改变平台芯片计数口径或 `ipcArgsNaming.test.ts` 规范。

## Comments

- 云端 Linux，基线 `78bd06c8`，Node v24.24.0 直接导入 `platformFilter.ts`。同一未决行 `{id:'uncataloged/pending',platforms:[]}`、空确认集合：`isPlatformLoading=true`，空选择与仅 Linux 均返回 true；GPUI 的 `match_platform_set_with_loading` 在空选择时首先返回 false。模拟无 process 的页面环境，原 IPC dev 表达式实际为 true。另核对趋势榜裸远端行有独立的 loading 放行分支，我的应用对暂无平台行的记录也有独立放行分支。
- 在 `78bd06c8` 的前端源码导出上仅叠加本票，使用仓库锁定的依赖。通用行、裸趋势行、缺匹配平台行的已装项在 0/6 选择时均不显示；趋势未确认行仍可补齐侧栏计数。非空选择下 loading 行仍可见，确认后按平台归类。未修改 GPUI、DTO、计数规则或命名规范。
- 复验：直接导入 TS，空选择、仅 Linux、待确认与已确认 Other 的 5 条断言通过。云端 Linux / Vitest 3.2.7：`vitest run --maxWorkers=1` 定向 8 文件 179/179 通过（platformFilter 22、lifecycle 13、App.platformFilter 27、InstalledView 44、LaunchpadView 25、TrendsView 30、ipcArgsNaming 17、client 1）；覆盖搜索、目录、广场、收藏、我的应用、趋势与空选后全榜计数，DEV 对非法键报告、对 camelCase 不报。
- 同一独立切片 `pnpm --dir apps/tauri build`（tsc + Vite 6.4.3）通过，逐一扫描 dist/assets 中 26 个 JS，`[ipc-args]` 零命中。以上为 jsdom 与生产打包检查，未在原生 WebView 或 GPUI 窗口中手测；跨票集成门禁另计。

- 独立实施提交：`05020139`。
