# Issue 18 · 非首屏视图/CSS/语言包懒加载与 WebView 合成优化

Status: ready-for-agent
Blocked by: 15

[S05 · Tauri 订阅、图标与首屏](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [15](15-tauri-external-stores-and-context-split.md)。直接后续为 [26](../../08-shared-models/issues/26-unified-locales-and-design-tokens.md)（S08）。

## 目标与复现输入

1. `apps/tauri/dist/` 首屏急加载总计约 **1.02 MB**（未压缩）：`App.tsx:11-18` 急切导入 8/10 个视图（含 955 行 `InstalledView`、614 行 `LaunchpadSubmitModal` 等）；`i18n.ts:3-4` 同时把 `zh-CN.json`（67.1 KB）与 `en-US.json`（67.1 KB）打进入口 `index.js`；`main.tsx:4` 全量引入 29 个 CSS（146 KB 编译产物）；`vite.config.ts` 未配置 `manualChunks`。
2. `FeaturedView.tsx:70`、`CategoriesView.tsx:111`、`LatestView.tsx:74` 在全选全部平台时仍把约 366 个 `allowedIds` 序列化传入后端 IPC。
3. 全站 CSS 0 处使用 `content-visibility: auto` / `contain`；`base.css:45` 全局开启 `text-rendering: optimizeLegibility` 拖慢列表文本塑形；`components-modal.css:8-48` 在动画中持续全屏 `backdrop-filter: blur(16px)`。

## 生产入口

- `apps/tauri/src/{App.tsx:11-65,i18n.ts:1-50,main.tsx:1-20}`
- `apps/tauri/src/views/{LaunchpadView.tsx:1-25,FeaturedView.tsx:65-80,CategoriesView.tsx:105-120,LatestView.tsx:70-85}`
- `apps/tauri/src/styles/{fluent.css,base.css:40-95,components-app-card.css:1-30,components-modal.css:1-55}`
- `apps/tauri/vite.config.ts`、`apps/tauri/vite.demo.config.ts`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **路由与弹窗代码拆分**：保留 `FeaturedView` 与 `SearchResultsView` 同步加载以保障首屏零等待；将 `InstalledView`、`LaunchpadView`、`TrendsView`、`CategoriesView`、`LatestView`、`FavoritesView`、`LaunchpadSubmitModal`、`ShareBadgeModal` 改为 `lazyNamed` 懒加载（带轻量无闪烁 Suspense 占位，并支持侧栏 hover 预热 chunk）。
2. **CSS 与语言包拆分**：
   - 将重型非首屏专属样式（`components-launchpad.css`、`components-manage.css`、`components-developer-profile.css`、`components-pending.css`）从全局 `fluent.css` 迁入对应懒加载模块以触发 Vite 自动 CSS 拆包；
   - `i18n.ts` 启动时仅加载初始语言包，切换语言时动态 `import()` 另一套 JSON（测试环境同步可用、不破坏现有 `i18n.test.ts`）；
   - `vite.config.ts` 配置合理 `manualChunks`（如 `react-vendor`、`lucide-vendor`）。
3. **WebView 渲染与 IPC 减负**：
   - 为 `.app-card`、`.installed-list-row`、`.launchpad-card`、`.featured-shelf-card` 添加 `content-visibility: auto; contain: layout style;` 与合理 `contain-intrinsic-size`；
   - 将 `text-rendering: optimizeLegibility` 从 `body` 移除（可仅保留在大标题）；降低模态遮罩静态/动画模糊开销（兼顾 `prefers-reduced-motion`）；
   - 当 `selectedPlatforms.size === PLATFORM_IDS.length` 时，向 `get_featured_page` / `get_category_apps` / `get_latest_catalog_apps` 传 `allowedIds: undefined`（确认后端 `None` 表示不限平台）。

## 实施验收清单

- [ ] 执行 `pnpm --dir apps/tauri build` 并在 `## Comments` 记录优化前后入口首屏 JS + CSS 总字节数，统计启动实际加载的所有入口和依赖分块，验证非首屏资源退出关键路径且总字节下降。40% 为观测目标，按同环境实测基线计算。
- [ ] 执行 `pnpm --dir apps/tauri build:demo` 成功且 Live Demo 切换视图与切换中英文语言无报错。
- [ ] 单测验证全选平台时不再向 IPC 传递 366 长度 `allowedIds` 数组，取消任意平台后仍精准传递筛选集。
- [ ] `pnpm --dir apps/tauri check` 全绿（含 `App.*.test.tsx` 与 `i18n.test.ts`）。

## 边界与交付

不改变视觉外观与深浅色主题表现；`i18n` 动态加载须保证测试环境确定性初始化。

## Comments
