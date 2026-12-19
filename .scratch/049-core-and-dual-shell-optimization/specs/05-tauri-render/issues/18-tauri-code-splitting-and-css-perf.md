# Issue 18 · 非首屏视图/CSS/语言包懒加载与 WebView 合成优化

Status: resolved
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

- [x] 执行 `pnpm --dir apps/tauri build` 并在 `## Comments` 记录优化前后入口首屏 JS + CSS 总字节数，统计启动实际加载的所有入口和依赖分块，验证非首屏资源退出关键路径且总字节下降。40% 为观测目标，按同环境实测基线计算。
- [x] 执行 `pnpm --dir apps/tauri build:demo` 成功且 Live Demo 切换视图与切换中英文语言无报错。
- [x] 单测验证全选平台时不再向 IPC 传递 366 长度 `allowedIds` 数组，取消任意平台后仍精准传递筛选集。
- [x] `pnpm --dir apps/tauri check` 全绿（含 `App.*.test.tsx` 与 `i18n.test.ts`）。

## 边界与交付

不改变视觉外观与深浅色主题表现；`i18n` 动态加载须保证测试环境确定性初始化。

## Comments

### 实现与实际响应字节

- 精选与搜索仍同步依赖 App 入口；六个次要视图、投稿向导和分享徽章单独分块。侧栏指针/焦点预热只加载资源，不拉取视图数据；切路由时保留已显示内容，详情预热改为卡片交互触发。待加载样式随拥有它的视图/弹窗到达，保留原有全局样式顺序与主题色。
- 启动与 App 共用一次设置读数，只加载所选语言。设置 IPC 迟于 350ms 时先用系统语言启动，晚到的真实快照仍可应用；切换只取缺失词典，过期异步结果不覆盖新选择。测试环境先装载完整词典。稳定包和 Demo 同样隔离 React/Lucide vendor。
- 卡片、已装行以 intrinsic size 保留滚动布局，非活动卡片才使用内容可见性/隔离，悬停或聚焦的控件不裁剪。去除全局文本塑形提示，遮罩不再全窗动画，静态模糊降至 8px；减弱动态模式不使用模糊或面板动画。
- 六平台全选时不序列化 `allowedIds`，Core 独立保留分类/时间窗/隐藏规则；子集仍准确在分页前筛选。分类与最新页签名及精选筛选仍按稳定输入缓存，可响应目录成员变化。

对照为干净 `e877ed7b` 与仅叠加 18。两个构建分别以 Chromium 156、1280×800、每次全新配置和 loopback HTTP/identity 编码，等待真实目标页面出现后 1.2 秒，统计实际请求的同源 JS/CSS 响应体。每组 3 次结果完全相同：

| 实际载入页面 | 前 JS / CSS | 后 JS / CSS | 合计变化 |
| --- | ---: | ---: | ---: |
| 稳定打包版显示真正首卡（用仓库测试 IPC） | 939,917 / 147,809 B | 724,796 / 92,525 B | 1,087,726 → 817,321 B（−24.86%） |
| Demo 首页真实首卡 | 1,346,912 / 147,389 B | 1,140,199 / 92,178 B | 1,494,301 → 1,232,377 B（−17.53%） |
| 稳定包裸浏览器桌面门槛，**不是首页** | 882,351 / 147,809 B | 360,873 / 92,525 B | 1,030,160 → 453,398 B（−55.99%） |

稳定首卡与 Demo 的降幅未达 40% 观察目标。首卡路径未加载任何次要路由、投稿/分享或详情分块，也只取一个词典。冷 Chromium 稳定包与 Demo 各用中文、英文初始配置跑通：侧栏预热、视图切换、语言与主题往返、详情和延迟弹窗、减弱动态遮罩。IPC 对照中，全选三条实际调用原来均传 368 个 ID；`get_featured_page` / `get_category_apps` / `get_latest_catalog_apps` 的 JSON 参数体分别从 8,108/8,124/8,132 B 降为 24/40/48 B。取消 Windows 后，两个浏览器模式下三路都传相同的 328 个当前可见 ID。

范围：稳定包使用注入的仓库测试 IPC（不计入响应字节），Demo 使用其实际发行 mock。未验证原生 WebView、真实网络、远程图标或原生合成帧耗时。

同一冻结源的 `pnpm --dir apps/tauri build`、`build:demo` 均通过；`pnpm --dir apps/tauri check --maxWorkers=1` 通过 172 文件、1893/1893（含 `App.*.test.tsx`、`i18n.test.ts`、CSP 与直接调用边界）。
- 实现与关联验证提交：`9504116a`。
