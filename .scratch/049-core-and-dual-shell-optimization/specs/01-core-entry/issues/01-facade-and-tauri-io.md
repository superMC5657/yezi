# Issue 01 · 统一双壳门面、Linux deb 刷新与 Tauri 阻塞调用隔离

Status: ready-for-agent
Blocked by: none

[S01 · 共享门面与事件恢复](../spec.md) · [049 执行入口](../../../executor.md) · [验证命令](../../../executor.md#test-commands)

实施工单。没有直接前置。直接后续为 [03](03-dual-shell-architecture-guards.md)、[05](../../02-shell-correctness/issues/05-gpui-uninstall-and-launchpad-parity.md)（S02）、[07](../../02-shell-correctness/issues/07-deferred-startup-maintenance.md)（S02）、[12](../../04-ui-and-transactions/issues/12-gpui-async-db-offload.md)（S04）、[15](../../05-tauri-render/issues/15-tauri-external-stores-and-context-split.md)（S05）、[25](../../07-shared-capabilities/issues/25-stable-self-update.md)（S07）、[38](../../12-assets-and-caches/issues/38-tauri-yezi-asset-protocol-and-csp.md)（S12）。

## 目标与复现输入

当前 Tauri `apps/tauri/src-tauri/src/commands.rs` 中约 125 个命令绝大部分绕过 `CoreRuntime` 门面直接调用 `yezi_core::services::*(&rt.state, ...)`，已经引发两类真实双壳漂移：
1. `InstallerFacade::get_installed_apps`（`facades.rs:342-352`）在 Linux 下会刷新 `deb_pending_intents()`，而 Tauri `commands::get_installed_apps`（`commands.rs:894-897`）直接调 `services::get_installed_apps`，静默跳过 `refresh_deb`；
2. GPUI 在 `spawn_core_with` 统一注入 `core.scope(fut)`，而 Tauri 需每个命令手动包裹，导致 `catalog_draft::move_in_to_draft` 与 `IconsFacade` 等链路丢失实例级 `RuntimeSignals::scope`。

## 生产入口

- `crates/yezi-core/src/services/{facades.rs:1-1164,installer_query.rs:79-110,catalog_draft.rs:55}`
- `crates/yezi-core/src/runtime.rs:558-660`
- `apps/tauri/src-tauri/src/commands.rs:1-1478`

行号按 `712eed82` 定位，实施时核对当前函数及其上下游。

## 实施范围

1. 将 Linux `deb_pending_intents()` 检查与 `installer::startup::refresh_deb` 从 `InstallerFacade::get_installed_apps` 下沉至 `services::installer_query::get_installed_apps`（同步核对 `installed_inventory_json` 与 `updates_check::check_for_updates` 入口）。
2. 在 `CoreRuntime` 各门面（`facades.rs`）中补齐 `commands.rs` 当前直接调 `services::*` 但门面尚未暴露的全部方法，并为所有触发网络/图标/OAuth/广场/趋势/更新的异步门面方法统一包裹 `self.state.scope(async move { ... }).await`。
3. 将 `apps/tauri/src-tauri/src/commands.rs` 全部命令切换为调用 `rt.<facade>().<method>(...)`，移除命令层散落的手动 `rt.state.scope(...)` 样板，将 `uninstall_history_page`、`preview_single_file` 纳入第 5 项的统一隔离规则。
4. 对遗留的同步命令采用 `async fn` 和后台隔离。严禁更改任何 Tauri 命令名、camelCase 请求键或响应/事件字段名。
5. 在同一次命令迁移中审计全部 `#[tauri::command]`，包括缓存、`show_file_in_folder`、`open_folder`。门面已异步时直接 `await`，同步 DB/文件工作通过现有阻塞池隔离，优先把双端共有的阻塞段封装在 Core。避免异步函数体内直接抢锁和重复包裹。纯内存读取可同步。检查 `window_size.rs` 的加载与退出写入。
6. 补齐 `NetworkFacade::list_host_quotas`、设置读取、窗口尺寸计算输入与保存。一次替换 GPUI `window.rs:43,82`、`theme/mod.rs:133`、`stores/app_store/startup.rs:113` 的四处直锁，覆盖跨行调用。窗口计算用已读配置，保存使用有序写入，退出等待最后一笔。12 统一首帧配置的传递。
7. 调整受影响的两壳调用点与测试夹具，保持每次提交可编译。保留当前数据库实现，后续替换只发生在 Core 内部。

## 实施验收清单

- [ ] `InstallerFacade::get_installed_apps` 与 Tauri `commands::get_installed_apps` 走同一 `installer_query::get_installed_apps` 路径，Linux pending deb intent 刷新逻辑不再仅存于 `facades.rs`。
- [ ] `apps/tauri/src-tauri/src/commands.rs` 零直接调用 `yezi_core::services::*(&rt.state, ...)`，100% 通过 `rt.<facade>()` 派发。
- [ ] 新增回归测试证明 `IconsFacade` 与 `CustomAppsFacade::move_in_to_draft` 在未额外外包 `state.scope(...)` 时也能把 401/配额信号路由到本实例 `RuntimeSignals`。
- [ ] `cargo test --locked -p yezi-tauri`、`cargo test --locked -p yezi-gpui`、`pnpm --dir apps/tauri test` 全绿。
- [ ] Tauri 用慢库、慢磁盘桩验证设置、历史、预览和打开目录不会阻塞 UI，错误映射不变。GPUI 启动配额、主题、窗口尺寸及退出保存通过读写失败和重启测试。
- [ ] 对照命令注册表核对 IPC 参数、返回值和 Demo，GPUI 生产代码无 `.state.db()`。

## 边界与交付

统一入口并隔离阻塞操作，修复 `refresh_deb`/`scope` 分叉。保留现有 `Database` 锁模型与前端 IPC 契约。

## Comments
