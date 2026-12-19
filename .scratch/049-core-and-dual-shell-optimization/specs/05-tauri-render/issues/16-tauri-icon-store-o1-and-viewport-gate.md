# Issue 16 · `iconStore` O(1) 按键订阅、可见区门控与并发上限

Status: resolved
Blocked by: 15

[S05 · Tauri 订阅、图标与首屏](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [15](15-tauri-external-stores-and-context-split.md)。直接后续为 [39](../../12-assets-and-caches/issues/39-tauri-web-asset-url-and-icon-ready-direct.md)（S12）。

## 目标与复现输入

1. `AppIcon.tsx:123-147` 向 `iconStore.ts:118-164` 的两个全局扁平 `Set` 注册监听器；每次图标就绪都会复制整个 `Set` 并遍历所有已挂载 `<AppIcon>`，N 个图标加载产生 **O(N²)** 主线程回调开销。
2. `iconStore.ts:255-259, 758-759` 将同一份 Base64 `data:` URI 按 `url`、`id`、`normalizeId(id)` 最多存 3 份键，600 容量实际仅容 ~200 张图。
3. `AppIcon.tsx:153-157` 无视 `loading="lazy"` 或视口可见性直接触发 `requestIconLocalCache`；`drainIconPreloadQueue`（`iconStore.ts:679-777`）在同一微任务中**无并发上限**发起全部 `get_or_fetch_icon` IPC；`useRowAnnotations.ts:42-61` 的 `useRowIconBackfill` 同样无并发限制。
4. `iconTone.ts:122-161` 对每张图新建 `<canvas>`、新分配 3 个 TypedArray，并逐字符哈希数十 KB Base64 字符串。

## 生产入口

- `apps/tauri/src/services/iconStore.ts:118-164, 250-270, 679-777`
- `apps/tauri/src/components/AppIcon.tsx:120-165, 275-295`
- `apps/tauri/src/views/shared/useRowAnnotations.ts:42-61`
- `apps/tauri/src/services/iconTone.ts:122-161`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **O(1) 按键订阅**：将 `iconWriteSubscribers` 与 `iconDataSubscribers` 从扁平 `Set` 改为 `Map<string, Set<() => void>>`（按规范 `appId` 与规范 `url` 分桶），在 `AppIcon` 中通过 `useSyncExternalStore` 按自身 key 订阅，单次图标到达仅唤醒匹配实例。
2. **去重数据缓存**：`iconDataCache` 改为单主键存储 + 轻量 `aliasToKey: Map<string, string>` 映射，保证 1 张图只占 1 个容量槽并按 LRU 淘汰。
3. **可见区门控与并发池**：
   - 在 `AppIcon` 引入共享单例 `IntersectionObserver`（`rootMargin: '240px'`，jsdom 环境自动降级直通），仅 `loading="eager"` 或进入预加载视口时调用 `requestIconLocalCache`；
   - `drainIconPreloadQueue` 限制最大同时在途 IPC 数为 **8**，完成后从队列续补；
   - `useRowIconBackfill` 限制并发数为 **4**。
4. **`iconTone.ts` 轻量复用**：复用模块级单例 32×32 `<canvas>` 与预分配 scratch TypedArray，优先以规范 `appId`/URL 作缓存键（不再逐字符哈希整段 Base64）。

## 实施验收清单

- [x] 单测挂载 50 个不同 `appId` 的 `<AppIcon>`，推送 1 个 `appId` 的图标就绪事件，断言仅触发目标 1 个实例的渲染回调（其余 49 个为 0 次）。
- [x] 单测验证同时入队 40 个未缓存图标 URL 时，`get_or_fetch_icon` 同时在途调用数不超过 8；`useRowIconBackfill` 同时在途数不超过 4。
- [x] 单测验证同一图标按 `url`/`id`/`normalizeId` 写入后只占用 1 个容量槽；`iconTone` 多次测量复用同一 Canvas 且分类结果与既有单测完全一致。
- [x] `pnpm --dir apps/tauri check` 全部通过。

## 边界与交付

保持 `admitIconHit` 的 L1–L5 与 4 路 `IconLane` 世代门控语义不变；自定义协议改造由 38–39 负责。

## Comments

- 前置 15 提交 `e877ed7b` 的纯归档与本单候选分别运行同一套 Chromium 156 夹具，各用 3 个新 profile。页面挂载真实 AppIcon、行回填 hook、Tauri JS SDK 与真实浏览器 Canvas；仅替换宿主 IPC 和事件源，禁用外网。以下为可观测结果，不是原生 WebView 帧时或网络性能。
  - 50 个 AppIcon，一个实际经 SDK 注册链投送的 `yezi://icon-ready`：写通知、数据通知各从 50 次缩到 1 次，无关实例回调各 49 → 0。始终仅目标真正重渲染（3 次含解码加载）；不能把原先的订阅回调次数当成 React 渲染次数。
  - 40 个未缓存 URL 的真实 JS 生产队列峰值 40 → 8；40 行空图标的实际 hook 峰值 40 → 4；每组含 4 个合成拒绝，全部 40 条仍排空。单张图三个键仍只发 1 次 IPC，缓存容量 3 → 1；真实读会刷新 LRU，逐出主键时同步移除别名。
  - 40 个已挂载图标，滚动前请求 40 → 10（5 个可见 lazy、5 个远处 eager）；30 个远处 lazy 等到滚动后才请求，所有 40 个最终各发一次。32×32 Canvas 3 个 → 1 个，3 个不同已解码图的结果保持 dark/light/neutral，重复图沿用结果。画布读取异常复位污染状态；有缓存版本的图用 appId/URL 与版本定位，其余内联数据只保留 32 个精确键，不显式逐字符哈希。
  - L5 不被晚到字节覆盖，失效的 IPC 要实际结束才归还槽位；行池跨视图共用，离开的视图撤销其未开始的任务。独立验证保留 URL 大小写不同路径及 L1–L5/世代回归；未提前切换 38–39 的资产协议。
  - 原始结果与可重放脚本：`.git/049-local/artifacts/s05/16/` 的 `e877ed7b.result.json`、`candidate.result.json`、`verify.py`、各自归档与源码校验记录。没有运行原生 Windows/macOS/Linux WebView，也没有声称首帧、端到端延迟或堆内存改善。
- 生产构建及 Demo 构建均 exit 0；独立聚焦的 4 个 Vitest 文件 18/18，覆盖键控投送、飞行上限/失败续补、L5 晚到拒绝、别名 LRU、跨视图取消和共享画布污染恢复。
- 锁定依赖的同一 e877ed7b 冻结候选，完整 `pnpm --dir apps/tauri check --maxWorkers=1` exit 0（TypeScript；175/175 文件，1898/1898 测试）。只关闭此环境的自动依赖重装，未过滤测试；原始日志 `full-check.log`，生产与 Demo 独立构建日志同目录。
- 实现与关联验证提交：`de2a1ea2`。
