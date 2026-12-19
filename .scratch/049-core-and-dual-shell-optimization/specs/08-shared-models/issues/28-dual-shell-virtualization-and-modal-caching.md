# Issue 28 · 双端剩余长列表虚拟化、弹窗缓存与分页 Hook 抽离

Status: resolved
Blocked by: 17, 19, 27

[S08 · 共享资源、领域规则与长列表](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。直接前置为 [17](../../05-tauri-render/issues/17-tauri-markdown-inplace-and-list-hotpaths.md)（S05）、[19](../../06-gpui-render/issues/19-gpui-catalog-zero-clone-and-indexes.md)（S06）、[27](27-shared-domain-models-in-yezi-model.md)。没有直接后续。

## 目标与复现输入

1. **GPUI 侧**：
   - `LaunchpadView`（`views/launchpad/mod.rs:67-125, 590-722`）未用已有 `Viewport::grid()` 而全量构建卡片，且 `render()` 内执行 `ensure_active_load` → `report_counts_if_needed` → `partitioned_views(...)` 后，L722 同帧又调第 2 遍 `partitioned_views(...)` 并夹带 `app_store` 状态写回；
   - `DeveloperProfileModal`（`modals/developer_profile/repos_list.rs:45-518`）每帧重跑 `filter_and_sort_other_repos` 并全量构建上百个仓库行；
   - `LaunchpadDiscussionModal`（`modals/launchpad_discussion/view.rs:1047-1068, 1660-1663`）撰写预览每帧以原始 `String` 构造 `MarkdownView` 重跑 18 个正则预处理；
   - `AppDetailModal`（`modals/app_detail/mod.rs:193, 884-905`）每次渲染（含下载进度 tick）重建 `DetailSnapshot`（克隆 `AppCore` 两次）。
2. **Tauri 侧**：
   - `InstalledView`、`CategoriesView`、`LatestView`、`SearchResultsView`、`FavoritesView` 全部无列表虚拟化，无限滚动不断累积 DOM 节点；
   - `CategoriesView`、`LatestView`、`SearchResultsView` 复制粘贴了 3 套几乎相同的 `IntersectionObserver` + `genRef` + `nextPageRef` + `loadingRef` 无限滚动状态机。

## 生产入口

- `apps/gpui/src/views/launchpad/mod.rs:65-130, 585-740`
- `apps/gpui/src/modals/{developer_profile/repos_list.rs,launchpad_discussion/view.rs:1040-1075,1655-1670,app_detail/mod.rs:80-125,880-915}`
- `apps/tauri/package.json`
- `apps/tauri/src/views/{InstalledView.tsx,CategoriesView.tsx,LatestView.tsx,SearchResultsView.tsx,FavoritesView.tsx}`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. **GPUI 虚拟化与弹窗缓存**：
   - `LaunchpadView` 按 `(feed_gen, sort_mode, selected_platforms)` 缓存分区结果，将 `ensure_active_load`/`report_counts_if_needed` 移出 `render()` 副作用（改到路由激活与数据到达回调），最近上架网格接入 `Viewport::grid()`；
   - `DeveloperProfileModal` 缓存过滤排序结果并将公共仓库列表接入 `uniform_list`/`Viewport`；
   - `LaunchpadDiscussionModal` 缓存 `composer_preview_doc: Option<(String, MarkdownDocument)>`，仅草稿文本变更时重建；
   - `AppDetailModal` 缓存 `DetailSnapshot`（依赖 27 的预排序资产），避免下载进度帧重复克隆 `AppCore`。
2. **Tauri 虚拟滚动与分页 Hook 收口**：
   - 在 `apps/tauri/package.json` 引入 `@tanstack/react-virtual`；
   - 抽离共享 `usePaginatedFeed` Hook 替换 `CategoriesView`、`LatestView`、`SearchResultsView` 三份重复分页状态机；
   - 为超过阈值（如 > 40 行）的 `InstalledView`、`CategoriesView`、`LatestView`、`SearchResultsView`、`FavoritesView` 接入虚拟滚动（兼容无限滚动加载哨兵、键盘焦点与窄窗响应式网格列数）。

## 实施验收清单

- [x] GPUI 单测验证 `LaunchpadView` 同一状态下多次 `render()` 不重复执行 `partitioned_views` 且不写入 `app_store`；`LaunchpadDiscussionModal` 同文本预览复用 `MarkdownDocument`。
- [x] Tauri 单测渲染 200 行列表时，实际挂载到 DOM 的行节点数量远小于 200（仅覆盖可见区 + overscan），且滚动/分页/搜索筛选/点击打开详情均正常。
- [x] 阶段全量门禁通过：`cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --locked --workspace --no-fail-fast`、`pnpm --dir apps/tauri check`、`pnpm --dir apps/tauri build`、`pnpm --dir apps/tauri build:demo`。

## 边界与交付

虚拟滚动必须保持键盘导航、无限滚动触发、空状态与 `<CountBadge>` 展示无回归。

## Comments

- GPUI 实际 TestPlatform，200 条数据、同一状态 6 次绘制：推广列表重复分区 12→0，卡片构造 1,200→72；作者列表构造 1,200→24，排序 6→0；相同草稿预处理 7→1、变化时 4→1；20 次进度更新重建详情 40→0，新元数据到达时 4→1。推广列表渲染路径无 store 写入。
- 独立的合并态键盘回归发现首个方案在 240 次 Tab 后不滚动；修复后同样输入实际滚动 664.5 px，Shift+Tab 后回到 332 px。向未挂载项的索引深链及 3→1 列重排保持目标，作者列表实际 Tab 到第 11 行并能回到第 7 行。仅一次前后余量，不渲染整个列表。未实测原生桌面合成帧率。
- Tauri 稳定构建在隔离 Chromium 中对 200 条数据跑 3 轮，旧版五个列表各挂载 200 行。新版本首屏／滚动／窄窗分别为分类 19/27/26、最新 18/26/25、已安装 16/23/23、收藏 18/26/26、搜索 19/26/25；实际可见 11–16。两种常规分页走完 1–10 页无重复，搜索过期成功与失败、40→41 阈值时的同 DOM 焦点、Tab/Shift+Tab 以及详情退出回焦通过。前一候选在阈值切换丢焦点，最终版已修正；Demo 内部真实路由 2/2。稳定构建的浏览器 IPC 为受控模拟，并非实际 WebView 或 Windows 安装器。
- 同一冷开法，稳定 JS 740,847→727,922 字节，CSS 92,525→92,901；Demo JS 1,160,093→1,147,540，CSS 92,178→92,554。CSS 略升，非全链路启动时延。
- 冻结组合源码 `df6ad41b`，重新编译工作区包，格式、全目标编译、严格 Clippy、架构 24/24、差异检查全过；Cargo 全仓 34 个二进制或文档目标，按各目标最终摘要计 2,109 通过、0 失败、21 既有忽略、只过滤 3 个本机 Unix socket 用例。GPUI 490 通过、3 既有忽略、同样 3 项过滤。Tauri 系统包夹具使用私有真实 dpkg 数据库。前端同一冻结源码 186 文件、1,979/1,979 通过，锁定依赖离线安装，稳定版和 Demo 构建均通过。
