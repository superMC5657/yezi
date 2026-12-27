# 页面布局

Tauri 和 GPUI 的页面宽度、边距、卡片列数与弹窗尺寸遵循同一套规则。数值写在 [config/yezi.toml](../../config/yezi.toml) 的 `[layout]`，两端都从那里读取。

## 单位：标准像素

**标准像素**是界面缩放 100% 时的 1 个逻辑像素：

> 标准像素 = 逻辑像素 ÷ 界面缩放

所有宽度先换算成标准像素再判断。窗口宽 1600、缩放 125% 时，布局与窗口宽 1280、缩放 100% 时相同，只是整体放大 1.25 倍。因此数值只有一套，不必按缩放比例分别设置。

## 主窗口启动尺寸

两个客户端都按显示器可用工作区的逻辑像素计算主窗口尺寸。首次启动以 1280 × 860 为基准，界面放大时尽量容纳四列紧凑卡片。宽、高各自最多占工作区的 90%，最小尺寸 1120 × 720 优先。例如工作区为 1440 × 820、界面缩放为 100% 时，初始窗口为 1280 × 738。

已有有效的窗口尺寸记录时优先恢复，受最小尺寸和工作区边界约束。最大化或最小化时关闭窗口会保留上次的常规尺寸。

## 卡片网格

一行只放 **1、2 或 4 张**，取每张不小于最小宽度时放得下的最多张数。不会出现 3 张。

| 卡片 | 用在哪 | 最小宽度 | 一行 2 张 | 一行 4 张 |
| --- | --- | --- | --- | --- |
| 紧凑 `Compact` | 精选 | 188 | 内容列 ≥ 392 | 内容列 ≥ 800 |
| 宽 `Wide` | 分类大厅、广场 | 392 | 内容列 ≥ 800 | 超出内容列上限，不会出现 |

- 判断用的是**内容列**的宽度，即去掉侧边栏和两侧边距、且不超过最大宽度的那一列，不是窗口宽度。
- 两种卡片的界线都是 800，精选变为 4 列时，分类和广场同时变为 2 列。
- 末行不满时留空，与上方各列对齐。精选的末行放大占满。

新页面只选卡片类型，不自定列数。

## 列表

最新、趋势、星标、搜索结果、分类子页、「我的应用」和「收录」始终一行一个应用。

窗口不超过 `list_row_compact_max_window` 时，应用行让出简介和平台标签，名称与按钮保持完整。

## 弹窗

所有弹窗都用 `ModalShell`，宽高由它统一计算。弹窗自己只选宽度档，不写任何宽高数值。

| 档位 | 宽度 | 用在哪 |
| --- | --- | --- |
| `sm` | 480 | 确认，或只填一项：新建草稿、填写 Issue 链接、安装位置、终端与工具选项、安装确认、卸载确认 |
| `md` | 640 | 表单与分享：编辑草稿、分享徽章、应用合集 |
| `lg` | 800 | 详情与列表：应用详情、广场讨论、开发者主页、规则管理、导入应用 |
| `xl` | 960 | 双栏向导：广场投稿 |

- 窗口放不下时，弹窗让出四周的 `modal_margin`，其余宽度占满。
- 高度默认随内容，最高占去掉边距后窗口高度的 `modal_height_percent`，超出后内容区滚动。
- 内容会筛选、切换或陆续加载时改为撑满，始终保持最大高度，避免弹窗忽高忽低：广场讨论、开发者主页、规则管理。

菜单、弹出面板等浮层不是弹窗，尺寸跟随触发它的控件，见[界面外观](../adr/0040-neutral-flat-interface.md)。

## 参数

| 键 | 含义 |
| --- | --- |
| `content_max_width` | 内容列最大宽度，超出后居中 |
| `settings_max_width` | 设置页内容列最大宽度 |
| `gutter_percent` / `gutter_min` / `gutter_max` | 内容列两侧边距：窗口宽度的百分比及上下限 |
| `card_gap` | 卡片间距 |
| `compact_card_min_width` / `wide_card_min_width` | 两种卡片的最小宽度，列数由它们算出 |
| `hero_visual_min_width` | 精选横幅显示左侧图标区所需的宽度 |
| `list_row_compact_max_window` | 应用行开始精简的窗口宽度 |
| `sidebar_width` | 侧边栏展开时的默认宽度，双击边缘恢复到它 |
| `sidebar_min_width` / `sidebar_max_width` | 拖动侧边栏边缘调宽的下限和上限 |
| `modal_sm_width` / `modal_md_width` / `modal_lg_width` / `modal_xl_width` | 弹窗的四档宽度 |
| `modal_margin` | 弹窗与窗口边缘的最小距离 |
| `modal_height_percent` | 弹窗最大高度，占去掉边距后窗口高度的百分比 |

改动后重新构建生效。Tauri 的样式在构建时生成，运行中无法替换，所以 `[layout]` 由 `[compile_locks]` 锁定，用户目录里的 `yezi.toml` 不能覆盖它。

首次启动的窗口宽度也由这里算出，保证侧边栏为默认宽度时精选一行放得下 4 张。

`sidebar_max_width` 受最小窗口限制：窗口 1120 × 720、缩放 150% 时，侧边栏拉到最宽，列表行仍要放得下名称与按钮。

## 在代码里使用

列数与弹窗尺寸的算法在 [layout.rs](../../crates/yezi-net/src/config/layout.rs)，由 `yezi-core::config` 导出。

**GPUI**

- 卡片网格用 `CardGrid::new(id, items, CardSize::…)`；条目多、只渲染可见行的列表用 `Viewport::grid`。
- 标准像素转为屏幕尺寸用 `theme.space(…)`，屏幕尺寸转为标准像素用 `theme.standard(…)`。
- 比较宽度前先经过 `theme.standard`，不要拿窗口的原始宽度与固定数值比较。
- 弹窗用 `ModalShell::new(id).size(ModalSize::…)`，撑满加 `.fill_height()`，内容区自己排布分区时加 `.flush()` 去掉留白。

**Tauri**

- 卡片网格用类名 `card-grid card-grid-compact` 或 `card-grid card-grid-wide`。
- 样式里用 `layout(<名称>)` 取值，构建时由 [vite.layout.ts](../../apps/tauri/vite.layout.ts) 换成数值，名称不存在时构建失败。
- 按宽度变化的规则写 `@container app-window (…)` 或 `@container content (…)`，不写 `@media`。界面缩放由 `zoom` 实现，`@media` 判断的仍是缩放前的宽度。
- 用 `cqw` / `cqh` 代替 `vw` / `vh`，后者会被缩放再放大一次。
- 弹窗用 `<ModalShell size="…">`，撑满加 `fillHeight`。`panelClassName` 只用来调整内部样式，不写宽高。

单个组件内部的收窄界线（如弹窗在多宽时改为单列）留在组件里，单位同样是标准像素。

## 检查

- `crates/yezi-net/src/config/`：列数与弹窗尺寸的算法、各缩放比例下的一致性，以及 `[layout]` 的键完整有效。
- `apps/tauri/src/styles/layout.test.ts`：各页使用共享网格，样式不含 `@media` 宽度判断和 `vw` / `vh`，弹窗的宽高只出现在 `components-modal.css`。
- `apps/gpui/src/modals/modal_host.rs`：每种弹窗在 100% / 110% / 125% / 150% 下的宽度与高度。新增弹窗要在这里登记档位，否则测试编译不过。
- `apps/gpui/src/stores/tests/runtime_scenarios.rs`：真实布局在 100% / 110% / 125% / 150% 下列数与位置一致，最小窗口下列表行放得下名称与按钮；侧边栏拖动不超出上下限。
