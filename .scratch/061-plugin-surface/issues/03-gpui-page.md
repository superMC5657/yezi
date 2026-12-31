# 03　GPUI：插件页

Status: resolved

[061 规格](../spec.md) · 前置 [01](01-core.md)

## 交付

- `ViewType`、`VIEW_TYPES` 与 `ViewRoute` 加入 `Plugins`，顺序、路由名和侧边栏分组与 Tauri 一致。同步更新依赖「9 个视图」的断言与注释。
- 新建 `views/plugins`，首次访问时创建。数据取自 `AppStore::plugins`，不另建快照。
- 从 `PluginDialog` 拆出列表、编辑、安装预览、市场任务与运行环境状态，页面和弹窗共用同一套请求归属与取消逻辑。弹窗只保留运行命令、应用选择，以及从应用详情进入的配置。
- `OpenModal::Plugins` 不再表示管理页。清理 `modal_host.rs` 中对应的尺寸登记和分支。
- 三个标签都用 `CardGrid` 与 `CardSize::Wide`，开关用现有组件，数量用 `CountBadge` 与 `CountLabel`。
- 删除 `views/settings/data_backup.rs` 中的插件行和搜索关键词。

## 验收

- 标签归属、更新数量、缺少配置时的去向与 Tauri 一致，断言共用 Core 的结果。
- 设置改动即时保存。切换页面、返回或关闭弹窗前先保存已输入的文字，按 Esc 放弃。
- 切换页面不取消下载，关闭窗口仍按现有方式等待已提交的安装。
- 视图往返时恢复标签、搜索与滚动位置。离屏时不因插件修订号变化而重绘。
- 覆盖键盘焦点、Esc、中英文、深浅色、100% 至 150% 缩放和侧边栏折叠。
- 迁移 `modals/plugins/tests.rs` 中的管理页用例，不删减场景。`cargo test -p yezi-gpui` 与 Clippy 通过。

## Comments

- 页面和弹窗共用 `views/plugins` 中的 `PluginPanel`。页面持有标签、搜索与详情，弹窗只承担应用选择和从正文打开的配置。
- `OpenModal::Plugins` 由 `OpenModal::PluginSetup` 取代，分为单个插件的设置和 AI 服务列表。所在的应用详情关闭时，配置弹窗一起关闭。
- 原有管理页用例随代码迁到 `views/plugins/tests`。
