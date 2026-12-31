# 02　Tauri：插件页

Status: resolved

[061 规格](../spec.md) · 前置 [01](01-core.md)

## 交付

- `VIEW_TYPES` 在 `pending` 与 `settings` 之间加入 `plugins`，侧边栏放入「我的内容」组，图标用 `Puzzle`，角标取 `updates` 的数量。`yezi://view/plugins` 可直接打开。
- 新建 `views/PluginsView`，与其他页面一样懒加载和预加载。页头用 `PageHeader`，标签用 `SegmentedControl` 与 `CountLabel`。「已安装」按[数量规范](../../../docs/guides/count-display.md)显示数量，包括 0。有更新的标签加圆点，并给出读屏说明。
- 三个标签按 `shelves` 取数据。都用 `card-grid-wide`。内置与已安装的卡片：图标、名称、最多两行的说明或原因、更新、开关，点击卡片进入详情。发现页按 README、更新日志、应用对比、AI 服务筛选。
- 详情页复用 `Editor` 的表单，补上使用位置、数据去向、费用、回退、撤销授权和清除数据。返回时恢复原标签、搜索与滚动位置。
- 从 `Manager` 拆出安装预览、请求归属和运行环境行，供页面与弹窗共用。`Manager` 只保留从应用详情进入的配置弹窗。
- 删除 `PluginsRow`，以及设置页搜索中的插件关键词。把文案与 [SDK 指南](../../../docs/guides/plugin-sdk.md)中的「插件管理」改为「插件」页。
- Demo 同步三种状态：全部关闭、已启用部分、有第三方插件。
- 在 ADR-0040 补充侧边栏条目与插件图标用色。

## 验收

- 未配置市场时，发现页显示未开放和「从文件安装」，不显示刷新或错误。
- 开关提交期间禁止重复点击，失败后恢复原状态并在卡片上说明原因。
- 离开页面再返回时，进行中的下载仍有进度。迟到的预览不覆盖当前页面。
- 设置改动即时保存，没存上时说明原因并保留输入的文字。
- 从应用详情进入配置，点「完成」后回到原来的阅读位置。
- 覆盖键盘操作、焦点返回、中英文、深浅色、最小窗口 1120 × 720 和 150% 缩放。
- `pnpm check` 与 `pnpm build:demo` 通过，含 `layout.test.ts`、`countDisplay.test.ts`、`noDirectInvoke.test.ts` 和 `ipcArgsNaming.test.ts`。

## Comments

- `pnpm check` 与 `pnpm build:demo` 通过。
- 在 Demo 中查看过浅色、深色、1120×720 与 150% 缩放下的英文界面（可用区域 747×480），无横向溢出。Demo 用 `?plugins=first|enabled|market` 选择初始状态。
- 从详情返回时搜索结果、滚动位置与焦点保持不变：搜索状态放在页面层，同一关键词刷新期间保留上一次结果。
