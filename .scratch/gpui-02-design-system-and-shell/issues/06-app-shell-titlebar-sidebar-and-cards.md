# Issue 06: 主窗口壳层：自定义标题栏、侧边栏与应用卡片/列表

Status: done
Blocked by: 02, 03, 04, 05

## Summary

构建 YeZi GPUI 主界面骨架：`MainShellView`、`TitleBar`、`Sidebar`、`ViewShell`、`AppCard`（紧凑列表行 + 精选卡片双变体）、虚拟化紧凑行列表 `AppRowList` 与精选卡片栅格 `FeaturedCardGrid`，实现完整的导航、全局搜索输入（含 IME 安全与历史下拉）、平台筛选芯片、账号胶囊、窗口控制及视图路由占位挂载点。

## Scope

- Allowed to modify:
  - `crates/yezi-gpui/src/shell/mod.rs`
  - `crates/yezi-gpui/src/shell/main_shell.rs`（顶栏 + 侧栏 + 主内容滚动区 + ToastLayer + ModalHost 插槽）
  - `crates/yezi-gpui/src/shell/titlebar.rs`
  - `crates/yezi-gpui/src/shell/sidebar.rs`
  - `crates/yezi-gpui/src/components/app_card.rs`（`AppCard`、`InstallActionButton`、`AppRowList`、`FeaturedCardGrid`）
  - `crates/yezi-gpui/src/views/view_shell.rs`（`ViewShell` 容器、滚动记忆绑定）
  - `crates/yezi-gpui/src/main.rs`（将根视图切换为 `MainShellView`）
- Do not modify:
  - `crates/yezi-core/**`

## Implementation Details

1. **自定义无边框标题栏（`titlebar.rs`，对标 `gpui-baseline:src/components/TitleBar.tsx`）**：
   - 左侧：侧栏折叠按钮 + `BrandLogo`（新芽图标）+ 应用名（macOS 左侧预留红绿灯宽度，Windows/Linux 右侧渲染原生最小化/最大化-还原/关闭按钮）；空白区域声明 `window_control_area(WindowControlArea::Drag)` 并支持双击最大化/还原；
   - 中部：Linear Cmd+K 风格搜索框（基于 `gpui-component` `InputState`）：
     - 全局快捷键 `Ctrl+K`（macOS `Cmd+K`）聚焦并全选（有模态弹窗打开时让位给弹窗焦点陷阱）；`Escape` 收起历史下拉并失焦；
     - 250ms 防抖输入：输入立即通知 `SearchStore` 清空旧在线残留，防抖后触发本地搜索并路由至 `ViewType::Home` 搜索态；
     - 中文/日文/韩文 IME 组合输入态安全：处于 IME composition 期间按回车绝不误触提交；确认回车立即搜索并调用 `record_search_query` 更新历史；
     - 聚焦时弹出搜索历史浮层（展示最近搜索词、单条删除 `remove_search_query`、清空全部 `clear_search_history`）。
   - 右侧：语言切换按钮（中/EN）、主题切换按钮（亮/暗快速切换），以及 Windows/Linux 窗口三键。
2. **可折叠侧边栏（`sidebar.rs`，对标 `gpui-baseline:src/components/Sidebar.tsx` 与 `layout-sidebar.css`）**：
   - 固定展开宽约 `220px`、折叠宽约 `56px`（仅图标 + tooltip）；右边框 1px `border_subtle`；
   - 严格按 `VIEW_TYPES` 渲染 3 个分组 + 底部固定区：
     - **发现（Discovery）**：精选 (`home`)、最新入库 (`latest`)、分类 (`categories`)、趋势榜 (`trends`)、广场 (`launchpad`)、收录 (`pending` + `hide_zero` `CountBadge`)；
     - **管理（Assets）**：我的应用 (`installed` + `updates_count` `hide_zero` `CountBadge`)、收藏 (`favorites` + `favorites_count` `hide_zero` `CountBadge`)；
     - **平台（Platforms）**：标题行右侧带「全部」一键重置按钮（非全选时高亮），下方 3×2 网格渲染 6 枚平台筛选芯片（平台图标 + 第二行小号视图动态计数 `platform_counts[p]`，芯片选中态边框与底色高亮）；
     - **底部固定区**：设置 (`settings`) + **GitHub 登录胶囊 (`AccountCapsule`)**（未登录显示快捷登录入口，已登录显示 `CachedAvatar` + 用户名，点击导航至 `settings` 并滚动定位 `#settings-account`）。
3. **应用卡片与布局（`app_card.rs`，对标 `gpui-baseline` 的 `AppCard.tsx`、`components-list-row.css`、`components-featured.css`）**：
   - 卡片内容：`AppIcon`（40×40 圆角框）、名称 + `VerifiedBadge`（官方蓝标/本地黄标）、单行/双行截断描述（按当前语言自动选 `description_en`/`description`）、版本/协议/分类元信息、`StarTag`、平台微型图标行、收藏心标/移入收录/快捷安装按钮（`InstallActionButton` 显示安装/启动/下载中进度百分比/卸载中/未纳管占位）；
   - 点击卡片主体打开详情弹窗；点击作者名打开开发者主页弹窗；
   - **布局口径以基线 CSS 为准**：
     - `AppRowList`：基线 `.app-grid` 是**单列紧凑行列表**（纵向 flex、行间距 4px、内容区最大宽 `min(100%, 1600px)`），供最新/分类子页/搜索/趋势/收藏等长列表使用，以 `uniform_list`（或 Spike 选定的虚拟列表）实现 400 行流畅滚动；
     - `FeaturedCardGrid`：基线 `.featured-card-grid` 按内容区容器宽度切列——`>= 800px` 4 列、`440..799px` 2 列、`< 440px` 1 列；`.featured-card-grid-pair` 固定 2 列、`< 440px` 1 列；
     - 广场网格（`repeat(auto-fill, minmax(320px, 1fr))`）与分类大厅 12 栅格由 Group 3 对应 Issue 实现；
     - `FOUR_COLUMN_CONTENT_WIDTH = 800` 与精选 4 列断点同口径（窗口启动宽度据此保证首屏一行 4 张）。
4. **主内容区滚动记忆（`view_shell.rs`）**：
   - 为每个非搜索态 `ViewType` 维护独立滚动偏移量记忆，切走再切回自动恢复原滚动位置（对标基线 `useViewScrollMemory`）。
5. **弹窗指令占位**：卡片/作者点击向 `NavigationStore` 派发 `OpenModal::AppDetail { app_id }` / `OpenModal::DeveloperProfile { owner }`；Group 5 完成前 `ModalHost` 插槽仅记录指令（测试可断言）。

## Acceptance Criteria

- [x] 启动 `yezi-gpui` 可见完整 Linear D4 壳层：顶栏、侧栏 9 项导航 + 6 平台芯片 + 账号胶囊、右侧主内容区与右下角 Toast 层。
- [x] 在侧栏切换任意视图、折叠/展开侧栏、多选/清空/一键重置平台芯片、切换深浅色与中英文，所有角标与视觉即时响应且无卡顿。
- [x] `Ctrl/Cmd+K` 正确聚焦搜索框、展示历史下拉、防抖触发搜索并在非 `home` 视图自动跳回 `home` 搜索态；`Escape` 正确失焦。
- [x] GPUI headless 测试验证：`FeaturedCardGrid` 在 1200 / 800 / 799 / 440 / 439 px 容器宽度下分别切出 4 / 4 / 2 / 2 / 1 列；`AppRowList` 400 行只渲染可见行；侧栏角标遵循 `hide_zero`；搜索框提交后 `AppStore` 状态正确切换；卡片点击派发 `OpenModal::AppDetail`。

## Comments

### 实施与验证摘要

- `crates/yezi-gpui/src/shell/{mod.rs, titlebar.rs, sidebar.rs, main_shell.rs}`：
  - `TitleBar`：40px 无边框标题栏，含 macOS 交通灯占位、Windows/Linux 原生最小化/最大化-还原/关闭控制、拖拽与双击缩放区、侧栏折叠开关、`BrandSprout` 品牌标志；中部 Linear `Cmd/Ctrl+K` 搜索框基于 `gpui-component` `InputState`，含弹窗焦点陷阱让位、`Escape` 收起下拉并失焦、250ms 防抖清空旧在线残留并路由至 `ViewType::Home` 搜索态、IME `is_composing()` 回车拦截、历史浮层（点击回填、单条删除、清空全部）；右侧语言 (`zh-CN`/`en-US`) 与主题 (`light`/`dark`) 快捷切换。
  - `Sidebar`：220px 展开 / 56px 折叠（图标 + tooltip），严格遍历 `VIEW_TYPES` 渲染发现/管理/平台三分组，`pending`/`installed`/`favorites` 角标遵循 `hide_zero`，平台栏含「全部」高亮重置与 3×2 六平台动态计数芯片，底部固定设置入口与 `AccountCapsule`（支持 `CachedAvatar` 与过期态，点击跳转 `settings` + `ViewFocus::SettingsAccount`）。
  - `MainShellView`：组装 `TitleBar`、`Sidebar`、`ViewShell`（挂载 `ViewRouter`）、`ToastLayer` 与可观察/可替换的 `ModalHost` 占位插槽。
- `crates/yezi-gpui/src/components/app_card.rs`：实现 `AppCard`（`CompactRow` 与 `FeaturedCard` 双变体）、`InstallActionButton`、单列虚拟化 `AppRowList`（`uniform_list`，4px 间距，最大宽 `1600px`）及基于容器实际测量宽度的 `FeaturedCardGrid`（`>=800` 4 列、`440..799` 2 列、`<440` 1 列及 `Pair` 2/1 列）。
- `crates/yezi-gpui/src/views/{mod.rs, view_shell.rs}`：实现 `ViewRouter` 集中路由与 `ViewShell` 每 `ViewType` 滚动记忆（`Home` 搜索态进入归零且不覆盖精选滚动位置）。
- `crates/yezi-gpui/src/{window.rs, main.rs}`：`init_components` 注册标题栏快捷键，`open_main_window` 将 `MainShellView` 挂载入 `gpui_component::Root`。
- 验证：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace` 全通过。
