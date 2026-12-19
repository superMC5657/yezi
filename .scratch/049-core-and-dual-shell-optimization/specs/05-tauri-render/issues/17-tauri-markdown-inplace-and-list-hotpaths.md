# Issue 17 · README 图片原地 DOM 回填、消列表 O(M×N) 与缓存 LRU 限幅

Status: resolved
Blocked by: 15

[S05 · Tauri 订阅、图标与首屏](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [15](15-tauri-external-stores-and-context-split.md)。直接后续为 [28](../../08-shared-models/issues/28-dual-shell-virtualization-and-modal-caching.md)（S08）、[39](../../12-assets-and-caches/issues/39-tauri-web-asset-url-and-icon-ready-direct.md)（S12）。

## 目标与复现输入

1. `assetCache.ts:171-263` 的 `useResolvedMarkdownImages` 每 200ms 对整份 README HTML 重跑 `new DOMParser().parseFromString(...)` → 写入多 MB Base64 → 序列化 `innerHTML` → 覆盖 `ReadmeSection.tsx:151` 的 `dangerouslySetInnerHTML`，导致整棵 README DOM 被反复销毁重建、已解码大图反复重解闪烁、选字与滚动位置丢失；`DiscussionMarkdown.tsx:9-13` 还额外执行了第 3 次 `DOMParser`。
2. `InstalledView.tsx:249` 已构建 `catalogById`，但 L761–762 与 `manageModel.ts:124-161` 在过滤/排序中仍对 `apps` 数组反复 `apps.find(...)`（O(M log M × N)）；`services/trends/enrich.ts:127-149` 同样 O(repos × N) 线性查找。
3. `TrendsView.tsx:284-288` 传入内联 `onQuickInstall` 箭头函数破坏 `AppCard` 的 `React.memo`；`FavoritesView.tsx:108-148` 派生数组未 `useMemo` 导致每次击键重复触发 `queueAssembledRowIcons`；`AppDetailModal/index.tsx:315` 每帧重算 `JSON.stringify` 并因下载进度 tick 重渲染整棵详情页。
4. `useDetailCacheSync.ts:165` 的 `appDetailMemoryCache`（每应用至多 4 别名键，含完整 README 与 Base64 图标）及 `useDetailReadme.ts:51` 的 `readmeVariantsCache` 均无容量上限，长会话持续增长内存。

## 生产入口

- `apps/tauri/src/services/assetCache.ts:171-264`
- `apps/tauri/src/components/AppDetailModal/{index.tsx:310-550,ReadmeSection.tsx:140-165,useDetailReadme.ts:50-275}`
- `apps/tauri/src/views/LaunchpadView/DiscussionMarkdown.tsx:1-40`
- `apps/tauri/src/views/{InstalledView.tsx:245-260,750-775,manage/manageModel.ts:120-165,TrendsView.tsx:280-295,FavoritesView.tsx:100-150}`
- `apps/tauri/src/services/trends/enrich.ts:125-155`、`apps/tauri/src/utils/appHelper.ts:15-35`
- `apps/tauri/src/app/hooks/useDetailCacheSync.ts:160-310`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **Markdown 图片原地补丁**：
   - 将 `useResolvedMarkdownImages` 重构为基于 `containerRef` 的原地回填 Hook（`prepared.html` 仅随 `baseHtml` 变更挂载一次，解析完成后直接对容器内匹配的 `img[data-yezi-src]` / `img[data-yezi-srcset]` 原地修改 `.src` / `.srcset` 并移除占位属性）；同步适配 `ReadmeSection`、`DiscussionMarkdown`、`ChangelogDrawer`。
   - `DiscussionMarkdown.tsx` 复用清洗/预处理阶段记录的原始图片 URL，移除第 3 次 `DOMParser`。
2. **消除 O(M×N) 查找与破 Memo 热点**：
   - `resolveAppIconInfo`、`resolveInstalledAppName`、`matchesInstalledSearch`、`filterAndSortInstalledApps` 接收 `catalogById: ReadonlyMap<string, AppSummary>`；`useTrendSession` / `enrich.ts` 预建归一化索引 `Map`；`CategoriesView` / `LatestView` 记忆化 `categoryStats` 与 `allowedKey`。
   - 稳定 `TrendsView.tsx:284` 的 `onQuickInstall`；为 `FavoritesView.tsx:108-136` 与 `StarredFeed.tsx:129-135` 补全 `useMemo`；将 `AppDetailModal` 内的下载进度状态收口至安装按钮子组件，避免 200ms 进刷 `Header`/`AssetList`/`ReadmeSection`/`SimilarAppsSection`。
3. **内存缓存有界 LRU**：
   - 为 `appDetailMemoryCache`（上限 48 条，规范主键 + 轻量别名索引）、`readmeVariantsCache`（上限 48 条）与 `detailReqSeqByIdRef` 增加有界 LRU / 清理策略。

## 实施验收清单

- [x] 单测验证 `ReadmeSection` 在多张图片分批异步返回时，容器内的文本节点与非目标 DOM 引用（`===`）保持不变，无整树卸载重建。
- [x] 单测验证 `FavoritesView` 输入搜索词时不再重复调用无关的 `queueAssembledRowIcons`，且 `TrendsView` 刷新时未变化 `AppCard` 不触发多余重渲染。
- [x] 单测验证向 `appDetailMemoryCache` / `readmeVariantsCache` 写入 80 个不同应用后，缓存尺寸稳定 ≤ 48 且最久未访问条目被淘汰。
- [x] `pnpm --dir apps/tauri check` 全部通过。

## 边界与交付

保持 `sanitize.ts` XSS 白名单与 ADR-0025 禁止 WebView 直连远端图片契约不变（解析失败保持透明占位）。

## Comments

基线与独立验收源：固定 `e877ed7baf1760493e422bf07f388c4a095478ae`（tree `275580a1d5fbfb5b9588c798449c480ea43431d9`）；改后仅叠加 17 的生产与单测文件，未并入并行票。Linux Node 24.24/Vitest 3.2.7；真实 Chromium 156.0.8078.79 采用 1280×800，每侧 3 个冷 profile。真实 `ReadmeSection` → `marked` → 净化 → 生产前端 API，仅 mock Tauri IPC；PNG 字节、Markdown 和代理调用序列相同。不是原生 Tauri WebView。

- README 的两张 256×192 PNG 分批实解码：两次原先的阅读行均从视口 Y=99.88 跳到 275.88 px（各 +176 px），现在都保持 99.88 px。每批额外 DOMParser 与子节点替换各由 1 变 0，文字、链接与两张图均保留引用，原选择 `[2,10]` 不再丢失。第三条失败继续显示透明占位，也不重挂；无直连远端图片请求。收图期间主动再滚 42 px 的独立样本中，锚定逻辑未调用程序滚动。讨论只需净化与预处理两次解析，点击已回填图片仍打开原链接；更新日志使用同一回填方式。
- 1,200 目录行、80 个已安装行按名滤排、40 条趋势匹配，单次目录 ID 读取分别从 509,994/32,391 降为 0/0，另各一次预建 1,200 行；输出顺序与身份映射摘要不变。收藏三个结果不变的输入重复入队 `2,2,2 → 0,0,0`，真正变化的子列表仍入队；趋势只切换刷新状态时未变的卡片额外渲染 `1 → 0`。独立详情下载的三个字节帧只更新进度组件，不重算详情选择序列化或替换 README。分类统计原已 memo；分类及最新页过滤签名在同目录引用的重绘中各只序列化一次。
- 80 个应用后，详情由 320 键/80 个完整快照降到 48 个规范主键/快照，别名仅指向规范键且随驱逐清理；README 变体由 80 命中降到严格 48 命中。提前重访问的旧项目保留，未访问的最旧项目淘汰，异构 forge 不串别名；切换正文不会把旧异步结果写入新节点。未落定详情请求序号亦限 48，结束清除。

验证：同输入对照 4/4；定向 8 文件 108/108；`pnpm --dir apps/tauri check --maxWorkers=2` 通过（173 文件，1,904/1,904）；生产与 Demo 构建、纯补丁干净重放均通过。未执行 Windows/macOS/Linux 原生 WebView 或真实公网图片端到端。
- 实现与关联验证提交：`1dfa8095`。
