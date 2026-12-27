# 09 · Tauri 展示发布来源并支持分仓投稿

Status: resolved
Repository: superMC5657/yezi
Blocked by: 07, 08

[主规格](../spec.md) · [验收用例](../acceptance.md)

## 交付

在 `apps/tauri/src-tauri/src/commands.rs` 保持薄转发，`apps/tauri/src/services/api/` 和类型定义对接共享核心。IPC 请求参数用 camelCase，响应和清单载荷内的 `release_repo` 保留 snake_case。

- 在 `components/AppDetailModal/` 保留源码、反馈与 README 入口，展示分仓来源和具体版本的发布页。根据核心状态展示加载、失败重试、无可用版本或当前设备无匹配包。补齐中英文文案。
- 详情选包、仅下载及 `app/hooks/useUpdatesState.ts` 的单项与批量更新传回当前目标身份。目标失效时清除旧选择，刷新并要求重新确认。旧请求不得覆盖当前弹窗。
- 在 `views/pending/` 的表单和草稿模型中提供可选发布仓字段、格式提示和错误反馈。预填与复制共用核心结果。对齐 Demo 的数据类型、样例和交互，不接入真实投稿。
- 保持同仓操作路径和既有布局规范。仓库解析、请求、选版与安装判断由共享核心完成。

## 验收

- [x] A01、A02、A05、A08–A12。验证 Tauri 调用参数、可见状态、发布页和源码页目标、空值省略与错误提示。
- [x] A13–A15。模拟响应晚到、切换应用、选包失效、重试和校验失败。确认旧回包不会恢复旧按钮或开始传输。
- [x] 组件与钩子覆盖加载期间同步、切换应用、过期资产只读、选包失效后的重试和批量跳过。传输与校验失败由共享安装引擎验证。
- [x] 覆盖组件、API、Demo 和 Rust 桥接边界。运行 `pnpm check` 及相关桥接测试。

## Comments

Tauri 组件、Demo、API 和注册 IPC 自动化通过。WebView2 真机交互未执行。 [验收记录](../acceptance.md#执行记录)
